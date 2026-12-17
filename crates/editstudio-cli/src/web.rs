//! Web pages by URL: a headless browser loads the page and takes it whole (not
//! only what fits on screen). Chromium browsers (Edge, Chrome, Brave, Helium...)
//! are driven over the DevTools protocol, Firefox over WebDriver BiDi.

use crate::out::Failure;
use base64::Engine as _;
use image::RgbaImage;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::io::{BufRead, BufReader, ErrorKind};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

/// The color scheme pages are asked for (`prefers-color-scheme`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Theme {
    /// Whatever the computer uses.
    System,
    Light,
    Dark,
}

/// The page and how to take it.
#[derive(Clone)]
pub struct Page {
    pub url: String,
    /// Browser window in CSS pixels.
    pub viewport: (u32, u32),
    /// The whole page, scrolled through, instead of the first screen.
    pub full: bool,
    /// Device pixels per CSS pixel: 2 gives a sharp, HiDPI-like capture.
    pub scale: f64,
    /// Extra settle time after the page loads, for fonts and animations.
    pub wait: Duration,
    pub browser: Option<PathBuf>,
    pub theme: Theme,
    /// Done on the page, in order, before it is taken.
    pub steps: Vec<Step>,
    /// A phone or tablet: Chromium also emulates touch and the mobile viewport.
    pub mobile: bool,
    /// The device preset it was taken as (`mobile`, `tablet`, `desktop`, `WxH`).
    pub device: Option<String>,
}

/// How to take the web pages of one command: the page settings and, for a
/// responsive review, the devices to take each URL on.
#[derive(Clone)]
pub struct Settings {
    pub page: Page,
    pub devices: Vec<Device>,
    /// The scale asked for; without it each device uses its own.
    pub scale: Option<f64>,
}

impl Settings {
    /// `url` on each device, or as `page` says when there are none.
    pub fn pages_for(&self, url: &str) -> Vec<Page> {
        let page = self.page.at(url.trim());
        if self.devices.is_empty() {
            return vec![page];
        }
        self.devices.iter().map(|d| page.on(d, self.scale)).collect()
    }
}

/// A screen to take a page on, for responsive reviews.
#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub name: String,
    pub viewport: (u32, u32),
    pub scale: f64,
    pub mobile: bool,
}

impl Device {
    /// `mobile` (390x844 at 2x), `tablet` (820x1180 at 2x), `desktop`
    /// (1440x900), or any `WxH` (at 1x).
    pub fn parse(text: &str) -> Result<Device, String> {
        let name = text.trim().to_ascii_lowercase();
        let preset = |viewport, scale, mobile| Device { name: name.clone(), viewport, scale, mobile };
        Ok(match name.as_str() {
            "mobile" | "phone" => preset((390, 844), 2.0, true),
            "tablet" => preset((820, 1180), 2.0, true),
            "desktop" => preset((1440, 900), 1.0, false),
            _ => {
                let (w, h) = name.split_once('x').ok_or("expected mobile, tablet, desktop or WxH")?;
                let (w, h): (u32, u32) = (w.parse().map_err(|_| "bad width")?, h.parse().map_err(|_| "bad height")?);
                if !(200..=4000).contains(&w) || !(200..=4000).contains(&h) {
                    return Err("a device is between 200x200 and 4000x4000".into());
                }
                preset((w, h), 1.0, false)
            }
        })
    }
}

/// Something done on a page before it is taken: open a menu, hover a button,
/// wait for an animation. Clicks and hovers are real mouse input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Click(String),
    Hover(String),
    Wait(u64),
    Eval(String),
}

impl Step {
    /// `click:SELECTOR`, `hover:SELECTOR`, `wait:MS` or `eval:JAVASCRIPT`.
    pub fn parse(text: &str) -> Result<Step, String> {
        let usage = "expected click:SELECTOR, hover:SELECTOR, wait:MS or eval:JAVASCRIPT";
        let (kind, arg) = text.split_once(':').ok_or(usage)?;
        let selector = arg.trim();
        match kind.trim().to_ascii_lowercase().as_str() {
            "click" if !selector.is_empty() => Ok(Step::Click(selector.to_owned())),
            "hover" if !selector.is_empty() => Ok(Step::Hover(selector.to_owned())),
            "wait" => selector
                .parse::<u64>()
                .ok()
                .filter(|ms| *ms <= 60_000)
                .map(Step::Wait)
                .ok_or_else(|| "wait takes milliseconds, up to 60000".to_owned()),
            "eval" if !arg.trim().is_empty() => Ok(Step::Eval(arg.to_owned())),
            _ => Err(usage.to_owned()),
        }
    }

    /// As `parse` reads it.
    pub fn text(&self) -> String {
        match self {
            Step::Click(s) => format!("click:{s}"),
            Step::Hover(s) => format!("hover:{s}"),
            Step::Wait(ms) => format!("wait:{ms}"),
            Step::Eval(js) => format!("eval:{js}"),
        }
    }

    /// The element's centre in the viewport, scrolled into view first.
    fn locate(selector: &str) -> String {
        let quoted = serde_json::to_string(selector).unwrap_or_default();
        format!(
            "(() => {{ const s = {quoted}; const el = document.querySelector(s); \
             if (!el) throw new Error('no element matches ' + s); \
             el.scrollIntoView({{ block: 'center', inline: 'center' }}); \
             const r = el.getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; }})()"
        )
    }
}

/// Runs `expression` in a Firefox tab; its result as BiDi gives it.
fn bidi_evaluate(socket: &mut Socket, context: &Value, expression: &str) -> Result<Value, Failure> {
    let result = socket.bidi(
        "script.evaluate",
        json!({ "expression": expression, "target": { "context": context }, "awaitPromise": true }),
    )?;
    if result["type"] == "exception" {
        let text = result["exceptionDetails"]["text"].as_str().unwrap_or("script error");
        return Err(failed(format!("browser script: {text}")));
    }
    Ok(result["result"].clone())
}

/// Pause after a click or hover, for menus and transitions to settle.
const SETTLE: Duration = Duration::from_millis(300);

fn step_failed(step: &Step, e: Failure) -> Failure {
    let reason = e.message.trim_start_matches("browser script: ").to_owned();
    failed(format!("step {}: {reason}", step.text()))
}

impl Page {
    /// These settings, for another URL.
    pub fn at(&self, url: &str) -> Page {
        Page { url: url.to_owned(), ..self.clone() }
    }

    /// These settings on `device`; `scale` overrides the device's own.
    pub fn on(&self, device: &Device, scale: Option<f64>) -> Page {
        Page {
            viewport: device.viewport,
            scale: scale.unwrap_or(device.scale),
            mobile: device.mobile,
            device: Some(device.name.clone()),
            ..self.clone()
        }
    }
}

/// http, https and file URLs: what `capture --url` and `new`/`add` load as web pages.
pub fn is_url(text: &str) -> bool {
    let lower = text.trim_start().to_ascii_lowercase();
    ["http://", "https://", "file://"].iter().any(|s| lower.starts_with(s))
}

/// How a page was taken, for the agent: what it asked for and what it got.
pub fn describe(page: &Page, shot: &Shot) -> Value {
    let mut source = json!({
        "url": page.url,
        "viewport": { "w": page.viewport.0, "h": page.viewport.1 },
        "fullPage": page.full,
        "browser": shot.browser.display().to_string(),
    });
    if let Some(device) = &page.device {
        source["device"] = json!(device);
    }
    if page.theme != Theme::System {
        source["theme"] = json!(if page.theme == Theme::Dark { "dark" } else { "light" });
    }
    if shot.signed_in {
        source["signedIn"] = json!(true);
    }
    if shot.truncated {
        source["truncated"] = json!("the page is taller than the largest page image: the bottom was cut");
    }
    if shot.slow {
        source["stillLoading"] = json!("the page was still loading after 30 s; taken as it was");
    }
    source
}

/// The context a page keeps: where it came from, for the agent reading
/// feedback, and how it was taken, so `recapture` takes it the same way.
pub fn context(page: &Page, shot: &Shot) -> Value {
    let mut context = json!({
        "url": shot.url,
        "title": shot.title,
        "viewport": { "w": page.viewport.0, "h": page.viewport.1 },
        "fullPage": page.full,
    });
    if page.theme != Theme::System {
        context["theme"] = json!(if page.theme == Theme::Dark { "dark" } else { "light" });
    }
    if let Some(device) = &page.device {
        context["device"] = json!(device);
    }
    if page.mobile {
        context["mobile"] = json!(true);
    }
    if !page.steps.is_empty() {
        context["steps"] = json!(page.steps.iter().map(Step::text).collect::<Vec<_>>());
    }
    context
}

/// How to take again a page that `context` describes: `base` (the browser,
/// the wait) with the page's URL, window, extent, theme and `scale`.
/// `None` when the page did not come from a URL.
pub fn again(base: &Page, context: Option<&Value>, scale: f64) -> Option<Page> {
    let context = context?;
    let url = context["url"].as_str().filter(|u| is_url(u))?;
    let mut page = base.at(url);
    let size = |key: &str| context["viewport"][key].as_u64().map(|v| v.clamp(200, 4000) as u32);
    if let (Some(w), Some(h)) = (size("w"), size("h")) {
        page.viewport = (w, h);
    }
    if let Some(full) = context["fullPage"].as_bool() {
        page.full = full;
    }
    page.theme = match context["theme"].as_str() {
        Some("dark") => Theme::Dark,
        Some("light") => Theme::Light,
        _ => Theme::System,
    };
    page.scale = scale.clamp(1.0, 4.0);
    page.mobile = context["mobile"].as_bool().unwrap_or(false);
    page.device = context["device"].as_str().map(str::to_owned);
    page.steps = context["steps"]
        .as_array()
        .map(|steps| steps.iter().filter_map(|s| Step::parse(s.as_str()?).ok()).collect())
        .unwrap_or_default();
    Some(page)
}

pub struct Shot {
    pub image: RgbaImage,
    pub url: String,
    pub title: String,
    /// The browser that took it.
    pub browser: PathBuf,
    /// The page was taller than one capture can hold and was cut at the bottom.
    pub truncated: bool,
    /// The page was still loading when the time ran out.
    pub slow: bool,
    /// Taken with the sign-ins of `editstudio login`.
    pub signed_in: bool,
}

/// Longest the page may take to load before it is taken as it is.
const LOAD_TIMEOUT: Duration = Duration::from_secs(30);
/// The network counts as done after this long with no request open.
const QUIET: Duration = Duration::from_millis(500);
/// Tallest single screenshot, in device pixels: GPU textures stop there.
/// Taller pages are taken in slices.
const MAX_HEIGHT: f64 = 16384.0;

fn failed(message: impl Into<String>) -> Failure {
    Failure::new("page_failed", 3, message)
}

fn browser_missing() -> Failure {
    Failure::new(
        "browser_not_found",
        3,
        "no Firefox, Edge, Chrome or other Chromium browser found to load the page: pass --browser <path> or set EDITSTUDIO_BROWSER",
    )
}

/// How a browser is driven.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Chromium,
    Firefox,
}

/// Firefox and its forks by their program name; anything else is taken for Chromium.
pub fn kind_of(path: &Path) -> Kind {
    let name = path.file_stem().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    if ["firefox", "librewolf", "waterfox", "floorp", "zen"].iter().any(|f| name.contains(f)) {
        Kind::Firefox
    } else {
        Kind::Chromium
    }
}

/// The browser to use: the one given, else the person's default browser,
/// else any installed Chromium browser or Firefox.
fn find_browser(given: Option<PathBuf>) -> Result<PathBuf, Failure> {
    if let Some(path) = given.or_else(|| std::env::var_os("EDITSTUDIO_BROWSER").map(PathBuf::from)) {
        return if path.is_file() {
            Ok(path)
        } else {
            Err(Failure::not_found(format!("browser {} does not exist", path.display())))
        };
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        candidates.extend(default_browser());
        // Where installers register them.
        for exe in ["msedge.exe", "chrome.exe", "brave.exe", "firefox.exe"] {
            for hive in ["HKCU", "HKLM"] {
                let key = format!(r"{hive}\SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{exe}");
                candidates.extend(reg_value(&key, None).map(|v| PathBuf::from(v.trim_matches('"'))));
            }
        }
        let env = |var: &str, default: &str| std::env::var_os(var).map_or_else(|| PathBuf::from(default), PathBuf::from);
        let x86 = env("ProgramFiles(x86)", r"C:\Program Files (x86)");
        let programs = env("ProgramW6432", r"C:\Program Files");
        candidates.push(x86.join(r"Microsoft\Edge\Application\msedge.exe"));
        candidates.push(programs.join(r"Google\Chrome\Application\chrome.exe"));
        candidates.push(x86.join(r"Google\Chrome\Application\chrome.exe"));
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            candidates.push(Path::new(&local).join(r"Google\Chrome\Application\chrome.exe"));
        }
        candidates.push(programs.join(r"Mozilla Firefox\firefox.exe"));
        // Windows 11 ships Edge's engine even where Edge itself was removed.
        candidates.extend(newest_edge_core(&x86.join(r"Microsoft\EdgeCore")));
    } else if cfg!(target_os = "macos") {
        for app in ["Google Chrome", "Microsoft Edge", "Chromium"] {
            candidates.push(PathBuf::from(format!("/Applications/{app}.app/Contents/MacOS/{app}")));
        }
        candidates.push(PathBuf::from("/Applications/Firefox.app/Contents/MacOS/firefox"));
    } else if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            for name in ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "microsoft-edge", "firefox"] {
                candidates.push(dir.join(name));
            }
        }
    }
    candidates.into_iter().find(|p| p.is_file()).ok_or_else(browser_missing)
}

/// The browser `capture --url` would use, for `doctor`.
pub fn installed_browser() -> Option<Value> {
    let path = find_browser(None).ok()?;
    let kind = match kind_of(&path) {
        Kind::Chromium => "chromium",
        Kind::Firefox => "firefox",
    };
    let signed_in = signed_in_dir(&path).is_some_and(|d| d.is_dir());
    Some(json!({ "path": path.display().to_string(), "kind": kind, "signedIn": signed_in }))
}

/// A registry value (`None`: the key's default value) on Windows.
fn reg_value(key: &str, name: Option<&str>) -> Option<String> {
    let mut command = Command::new("reg");
    command.args(["query", key]);
    match name {
        Some(name) => command.args(["/v", name]),
        None => command.arg("/ve"),
    };
    let out = command.stderr(Stdio::null()).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    // "    (Default)    REG_SZ    C:\...\chrome.exe" (the label is localized).
    text.lines().find_map(|line| line.split_once("REG_SZ").map(|(_, v)| v.trim().to_owned()))
}

/// The program that opens https links: the person's default browser.
fn default_browser() -> Option<PathBuf> {
    let choice = r"HKCU\Software\Microsoft\Windows\Shell\Associations\UrlAssociations\https\UserChoice";
    let prog_id = reg_value(choice, Some("ProgId"))?;
    // `"C:\Program Files\Mozilla Firefox\firefox.exe" -osint -url "%1"`
    let command = reg_value(&format!(r"HKCR\{prog_id}\shell\open\command"), None)?;
    let exe = match command.strip_prefix('"') {
        Some(rest) => rest.split('"').next()?.to_owned(),
        None => {
            let end = command.to_ascii_lowercase().find(".exe")? + 4;
            command[..end].to_owned()
        }
    };
    Some(PathBuf::from(exe))
}

fn newest_edge_core(dir: &Path) -> Option<PathBuf> {
    let mut versions: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path().join("msedge.exe")).collect();
    // Versions as numbers, so 159.0.10 sorts after 159.0.9.
    let key = |p: &PathBuf| -> Vec<u32> {
        let name = p.parent().and_then(|d| d.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        name.split('.').map(|n| n.parse().unwrap_or(0)).collect()
    };
    versions.sort_by_key(key);
    versions.into_iter().rev().find(|p| p.is_file())
}

/// A browser of our own, with a throwaway profile; closed when dropped.
struct Browser {
    child: Child,
    profile: PathBuf,
}

impl Drop for Browser {
    fn drop(&mut self) {
        // Asked to close already: give it a moment to do so cleanly.
        for _ in 0..30 {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        // The browser lets go of its profile a moment after it exits.
        for _ in 0..20 {
            if std::fs::remove_dir_all(&self.profile).is_ok() || !self.profile.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// Where `editstudio login` keeps a browser's sign-ins: one profile per
/// browser program (profiles of one browser do not open in another).
pub fn signed_in_dir(browser: &Path) -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_DATA_HOME"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local").join("share")))?;
    let stem = browser.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    // One program, one folder, however its path was written (C:/x, C:\x, c:\X).
    let full = std::fs::canonicalize(browser).unwrap_or_else(|_| browser.to_path_buf());
    let mut key = full.to_string_lossy().trim_start_matches(r"\\?\").to_lowercase();
    if cfg!(windows) {
        key = key.replace('/', "\\");
    }
    // FNV-1a: the same folder for the same program on every run and build.
    let hash = key
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3));
    Some(base.join("editStudio").join("browser").join(format!("{stem}-{:08x}", hash as u32)))
}

/// Copies a signed-in profile for one capture, leaving out caches (large,
/// rebuilt on their own) and the locks of a browser that may still have it open.
fn copy_profile(from: &Path, to: &Path) {
    const SKIP: &[&str] = &[
        "cache", "cache2", "code cache", "gpucache", "grshadercache", "shadercache", "dawncache",
        "graphitedawncache", "dawngraphitecache", "dawnwebgpucache", "startupcache", "crashpad",
        "crash reports", "minidumps", "thumbnails", "safe browsing", "optimizationguidepredictionmodels",
        "component_crx_cache", "parent.lock", "lock", ".parentlock", "singletonlock", "singletoncookie",
        "singletonsocket", "lockfile",
    ];
    let Ok(entries) = std::fs::read_dir(from) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if SKIP.contains(&name.as_str()) {
            continue;
        }
        let target = to.join(entry.file_name());
        match entry.file_type() {
            Ok(t) if t.is_dir() => {
                if std::fs::create_dir_all(&target).is_ok() {
                    copy_profile(&entry.path(), &target);
                }
            }
            // A file the browser holds open is skipped: the rest still signs in.
            Ok(t) if t.is_file() => drop(std::fs::copy(entry.path(), &target)),
            _ => {}
        }
    }
}

/// A throwaway profile for one browser start, with `browser`'s sign-ins when
/// `editstudio login` made some; true when it has them.
fn new_profile(browser: &Path) -> Result<(PathBuf, bool), Failure> {
    let profile = empty_profile()?;
    let signed_in = signed_in_dir(browser).filter(|dir| dir.is_dir());
    if let Some(dir) = &signed_in {
        copy_profile(dir, &profile);
    }
    Ok((profile, signed_in.is_some()))
}

fn empty_profile() -> Result<PathBuf, Failure> {
    // Pages load side by side: the counter keeps their profiles apart.
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let profile = std::env::temp_dir().join(format!("editstudio-browser-{}-{nanos}-{n}", std::process::id()));
    std::fs::create_dir_all(&profile).map_err(|e| Failure::io(format!("{}: {e}", profile.display())))?;
    Ok(profile)
}

fn not_started(path: &Path, e: impl std::fmt::Display) -> Failure {
    failed(format!("could not start {}: {e}", path.display()))
}

/// One WebSocket to the browser: commands answered by id, events kept for later.
struct Socket {
    ws: WebSocket<MaybeTlsStream<TcpStream>>,
    next: u64,
    events: Vec<Value>,
}

impl Socket {
    fn connect(url: &str) -> Result<Self, Failure> {
        let (ws, _) = tungstenite::connect(url).map_err(|e| failed(format!("browser connection: {e}")))?;
        if let MaybeTlsStream::Plain(stream) = ws.get_ref() {
            let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));
        }
        Ok(Self { ws, next: 1, events: Vec::new() })
    }

    /// The next message, or `None` when nothing came in this short while.
    fn receive(&mut self) -> Result<Option<Value>, Failure> {
        match self.ws.read() {
            Ok(Message::Text(text)) => Ok(serde_json::from_str(text.as_str()).ok()),
            Ok(_) => Ok(None),
            Err(tungstenite::Error::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => Ok(None),
            Err(e) => Err(failed(format!("the browser closed the connection: {e}"))),
        }
    }

    /// Sends `message` with a fresh id and returns the answer's `result`.
    fn send(&mut self, mut message: Value) -> Result<Value, Failure> {
        let id = self.next;
        self.next += 1;
        message["id"] = json!(id);
        let method = message["method"].as_str().unwrap_or_default().to_owned();
        self.ws.send(Message::Text(message.to_string().into())).map_err(|e| failed(format!("browser {method}: {e}")))?;
        let deadline = Instant::now() + LOAD_TIMEOUT + LOAD_TIMEOUT;
        while Instant::now() < deadline {
            let Some(reply) = self.receive()? else { continue };
            if reply["id"].as_u64() == Some(id) {
                if let Some(error) = reply.get("error") {
                    // DevTools: {error: {message}}; BiDi: {error: "code", message}.
                    let text = error["message"].as_str().or(reply["message"].as_str()).or(error.as_str());
                    return Err(failed(format!("browser {method}: {}", text.unwrap_or("error"))));
                }
                return Ok(reply["result"].clone());
            }
            if reply.get("method").is_some() {
                self.events.push(reply);
            }
        }
        Err(failed(format!("browser {method}: no answer")))
    }

    /// DevTools command, to the browser or to one page's session.
    fn cdp(&mut self, session: Option<&str>, method: &str, params: Value) -> Result<Value, Failure> {
        let mut message = json!({ "method": method, "params": params });
        if let Some(session) = session {
            message["sessionId"] = json!(session);
        }
        self.send(message)
    }

    /// WebDriver BiDi command.
    fn bidi(&mut self, method: &str, params: Value) -> Result<Value, Failure> {
        self.send(json!({ "method": method, "params": params }))
    }
}

/// Scrolls the page to the bottom a screen at a time, so lazy images load,
/// then back up. A page that fits on one screen has nothing to load.
const SCROLL_THROUGH: &str = "(async () => {
  const pause = ms => new Promise(r => setTimeout(r, ms));
  if (document.documentElement.scrollHeight <= innerHeight) return;
  for (let y = 0; y < document.documentElement.scrollHeight && y < 60000; y += innerHeight) {
    scrollTo(0, y);
    await pause(120);
  }
  scrollTo(0, 0);
  await pause(300);
})()";

/// Scrollbars take no room and do not show, like on a phone or a Mac.
const HIDE_SCROLLBARS: &str = "document.documentElement.style.scrollbarWidth = 'none'";

const PAGE_HEIGHT: &str =
    "Math.max(document.documentElement.scrollHeight, document.body ? document.body.scrollHeight : 0)";

/// How much of the page to take, in CSS pixels, and whether that cuts it
/// short: the whole page, up to the largest image a page may be.
fn extent(page: &Page, content: f64) -> (f64, bool) {
    if !page.full {
        return (page.viewport.1 as f64, false);
    }
    let height = content.ceil().max(page.viewport.1 as f64);
    let device_width = page.viewport.0 as f64 * page.scale;
    let most = (editstudio_core::MAX_PIXELS as f64 / device_width / page.scale).floor();
    (height.min(most), height > most)
}

/// The top `height` CSS pixels of the page, taken by `grab(y, h)` in slices a
/// GPU texture can hold and stacked into one image.
fn in_slices(
    page: &Page,
    height: f64,
    mut grab: impl FnMut(f64, f64) -> Result<RgbaImage, Failure>,
) -> Result<RgbaImage, Failure> {
    let slice = (MAX_HEIGHT / page.scale).floor();
    if height <= slice {
        return grab(0.0, height);
    }
    let mut parts = Vec::new();
    let mut y = 0.0;
    while y < height {
        let h = slice.min(height - y);
        parts.push(grab(y, h)?);
        y += h;
    }
    let width = parts.iter().map(|p| p.width()).max().unwrap_or(0);
    let mut image = RgbaImage::new(width, parts.iter().map(|p| p.height()).sum());
    let mut at = 0i64;
    for part in parts {
        image::imageops::replace(&mut image, &part, 0, at);
        at += part.height() as i64;
    }
    Ok(image)
}

fn decode(data: &Value) -> Result<RgbaImage, Failure> {
    let png = base64::engine::general_purpose::STANDARD
        .decode(data.as_str().unwrap_or_default())
        .map_err(|e| failed(format!("browser screenshot: {e}")))?;
    Ok(image::load_from_memory(&png).map_err(|e| failed(format!("browser screenshot: {e}")))?.to_rgba8())
}

fn unreachable(page: &Page, e: Failure) -> Failure {
    let reason = e.message.trim_start_matches("browser ").to_owned();
    failed(format!("{} could not be opened: {reason}", page.url)).with("url", page.url.clone())
}

/// Takes one page.
pub fn take(page: &Page) -> Result<Shot, Failure> {
    take_all(std::slice::from_ref(page)).pop().unwrap_or_else(|| Err(failed("nothing to take")))
}

fn copy(e: &Failure) -> Failure {
    Failure { code: e.code, message: e.message.clone(), exit: e.exit, details: e.details.clone() }
}

/// Takes several pages, results in the same order, starting each browser once:
/// pages that share a browser load one after another, each in a tab of its own.
/// (Firefox reads the theme when it starts, so it starts once per theme.)
pub fn take_all(pages: &[Page]) -> Vec<Result<Shot, Failure>> {
    let mut results: Vec<Option<Result<Shot, Failure>>> = pages.iter().map(|_| None).collect();
    let mut groups: Vec<(PathBuf, Theme, Vec<usize>)> = Vec::new();
    for (i, page) in pages.iter().enumerate() {
        match find_browser(page.browser.clone()) {
            Err(e) => results[i] = Some(Err(e)),
            Ok(path) => {
                let theme = if kind_of(&path) == Kind::Firefox { page.theme } else { Theme::System };
                match groups.iter_mut().find(|g| g.0 == path && g.1 == theme) {
                    Some(group) => group.2.push(i),
                    None => groups.push((path, theme, vec![i])),
                }
            }
        }
    }
    for (path, theme, indexes) in groups {
        match Driver::open(&path, pages[indexes[0]].viewport, theme) {
            Err(e) => {
                for i in indexes {
                    results[i] = Some(Err(copy(&e)));
                }
            }
            Ok(mut driver) => {
                for i in indexes {
                    let signed_in = driver.signed_in;
                    let shot = driver.take(&pages[i]).map(|shot| Shot { browser: path.clone(), signed_in, ..shot });
                    results[i] = Some(shot);
                }
            }
        }
    }
    results.into_iter().map(|r| r.unwrap_or_else(|| Err(failed("the page was not taken")))).collect()
}

/// A running browser and the connection that drives it; closed when dropped.
struct Driver {
    kind: Kind,
    socket: Socket,
    signed_in: bool,
    /// Dropped after `socket`, which asks it to close first.
    _browser: Browser,
}

impl Drop for Driver {
    fn drop(&mut self) {
        // Asked, not awaited: the browser may hang up before it answers.
        let method = if self.kind == Kind::Firefox { "browser.close" } else { "Browser.close" };
        let message = json!({ "id": self.socket.next, "method": method, "params": {} });
        let _ = self.socket.ws.send(Message::Text(message.to_string().into()));
    }
}

/// A quiet first run: no welcome pages, update checks or default-browser prompts.
const FIREFOX_PREFS: &str = r#"user_pref("browser.shell.checkDefaultBrowser", false);
user_pref("browser.aboutwelcome.enabled", false);
user_pref("browser.startup.homepage_override.mstone", "ignore");
user_pref("browser.startup.page", 0);
user_pref("startup.homepage_welcome_url", "about:blank");
user_pref("datareporting.policy.dataSubmissionEnabled", false);
user_pref("toolkit.telemetry.reportingpolicy.firstRun", false);
user_pref("app.update.disabledForTesting", true);
user_pref("browser.tabs.warnOnClose", false);
"#;

impl Driver {
    fn open(path: &Path, viewport: (u32, u32), theme: Theme) -> Result<Self, Failure> {
        match kind_of(path) {
            Kind::Chromium => Self::open_chromium(path, viewport),
            Kind::Firefox => Self::open_firefox(path, viewport, theme),
        }
    }

    fn open_chromium(path: &Path, viewport: (u32, u32)) -> Result<Self, Failure> {
        let (profile, signed_in) = new_profile(path)?;
        let child = Command::new(path)
            .arg("--headless=new")
            .arg("--remote-debugging-port=0")
            .arg(format!("--user-data-dir={}", profile.display()))
            .arg(format!("--window-size={},{}", viewport.0, viewport.1))
            .args([
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-extensions",
                "--disable-sync",
                "--disable-background-networking",
                "--hide-scrollbars",
                "--mute-audio",
                "about:blank",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| not_started(path, e))?;
        let browser = Browser { child, profile: profile.clone() };
        // The browser writes the port it picked, and its endpoint, to this file.
        let file = profile.join("DevToolsActivePort");
        let start = Instant::now();
        let endpoint = loop {
            if let Ok(text) = std::fs::read_to_string(&file) {
                let mut lines = text.lines();
                if let (Some(port), Some(endpoint)) = (lines.next(), lines.next()) {
                    break format!("ws://127.0.0.1:{}{}", port.trim(), endpoint.trim());
                }
            }
            if start.elapsed() > Duration::from_secs(20) {
                return Err(failed(format!("{} started but did not open its DevTools port", path.display())));
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let socket = Socket::connect(&endpoint)?;
        Ok(Self { kind: Kind::Chromium, socket, signed_in, _browser: browser })
    }

    fn open_firefox(path: &Path, viewport: (u32, u32), theme: Theme) -> Result<Self, Failure> {
        let (profile, signed_in) = new_profile(path)?;
        let mut prefs = FIREFOX_PREFS.to_owned();
        if theme != Theme::System {
            // 0 dark, 1 light: what pages see as prefers-color-scheme.
            let value = if theme == Theme::Dark { 0 } else { 1 };
            prefs.push_str(&format!("user_pref(\"layout.css.prefers-color-scheme.content-override\", {value});\n"));
        }
        std::fs::write(profile.join("user.js"), prefs).map_err(|e| Failure::io(format!("{}: {e}", profile.display())))?;
        let mut child = Command::new(path)
            .args(["--headless", "--no-remote", "--profile"])
            .arg(&profile)
            .args(["--remote-debugging-port", "0"])
            .arg(format!("--window-size={},{}", viewport.0, viewport.1))
            .arg("about:blank")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| not_started(path, e))?;
        // Firefox says where it listens on stderr: "WebDriver BiDi listening on ws://127.0.0.1:PORT".
        let stderr = child.stderr.take();
        let browser = Browser { child, profile };
        let (tx, rx) = std::sync::mpsc::channel();
        if let Some(stderr) = stderr {
            std::thread::spawn(move || {
                // Read to the end, so the browser never blocks on a full pipe.
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    if let Some(at) = line.find("WebDriver BiDi listening on ") {
                        let _ = tx.send(line[at + "WebDriver BiDi listening on ".len()..].trim().to_owned());
                    }
                }
            });
        }
        let endpoint = rx
            .recv_timeout(Duration::from_secs(30))
            .map_err(|_| failed(format!("{} started but did not open its WebDriver BiDi port", path.display())))?;
        let mut socket = Socket::connect(&format!("{}/session", endpoint.trim_end_matches('/')))?;
        socket.bidi("session.new", json!({ "capabilities": {} }))?;
        socket.bidi(
            "session.subscribe",
            json!({ "events": ["network.beforeRequestSent", "network.responseCompleted", "network.fetchError"] }),
        )?;
        Ok(Self { kind: Kind::Firefox, socket, signed_in, _browser: browser })
    }

    fn take(&mut self, page: &Page) -> Result<Shot, Failure> {
        self.socket.events.clear();
        match self.kind {
            Kind::Chromium => {
                let target = self.socket.cdp(None, "Target.createTarget", json!({ "url": "about:blank" }))?;
                let shot = self.take_chromium(page, &target["targetId"]);
                let _ = self.socket.cdp(None, "Target.closeTarget", json!({ "targetId": target["targetId"] }));
                shot
            }
            Kind::Firefox => {
                let tab = self.socket.bidi("browsingContext.create", json!({ "type": "tab" }))?;
                let context = tab["context"].clone();
                let shot = self.take_firefox(page, &context);
                let _ = self.socket.bidi("browsingContext.close", json!({ "context": context }));
                shot
            }
        }
    }

    fn take_chromium(&mut self, page: &Page, target: &Value) -> Result<Shot, Failure> {
        let socket = &mut self.socket;
        let attached = socket.cdp(None, "Target.attachToTarget", json!({ "targetId": target, "flatten": true }))?;
        let session = attached["sessionId"].as_str().ok_or_else(|| failed("browser: no page session"))?.to_owned();
        let s = Some(session.as_str());
        socket.cdp(s, "Page.enable", json!({}))?;
        socket.cdp(s, "Page.setLifecycleEventsEnabled", json!({ "enabled": true }))?;
        let (width, height) = page.viewport;
        socket.cdp(
            s,
            "Emulation.setDeviceMetricsOverride",
            json!({ "width": width, "height": height, "deviceScaleFactor": page.scale, "mobile": page.mobile }),
        )?;
        if page.mobile {
            socket.cdp(s, "Emulation.setTouchEmulationEnabled", json!({ "enabled": true, "maxTouchPoints": 5 }))?;
        }
        if page.theme != Theme::System {
            let scheme = if page.theme == Theme::Dark { "dark" } else { "light" };
            socket.cdp(
                s,
                "Emulation.setEmulatedMedia",
                json!({ "features": [{ "name": "prefers-color-scheme", "value": scheme }] }),
            )?;
        }

        let navigation = socket.cdp(s, "Page.navigate", json!({ "url": page.url })).map_err(|e| unreachable(page, e))?;
        if let Some(error) = navigation["errorText"].as_str().filter(|e| !e.is_empty()) {
            return Err(unreachable(page, failed(error.to_owned())));
        }
        // Loaded and the network quiet (no requests for half a second), or out of time.
        let loader = navigation["loaderId"].clone();
        let deadline = Instant::now() + LOAD_TIMEOUT;
        let quiet = loop {
            if let Some(i) = socket.events.iter().position(|e| {
                e["sessionId"].as_str() == s
                    && e["method"] == "Page.lifecycleEvent"
                    && e["params"]["name"] == "networkIdle"
                    && (loader.is_null() || e["params"]["loaderId"] == loader)
            }) {
                socket.events.drain(..=i);
                break true;
            }
            if Instant::now() >= deadline {
                break false;
            }
            if let Some(event) = socket.receive()? {
                socket.events.push(event);
            }
        };
        std::thread::sleep(page.wait);

        let evaluate = |socket: &mut Socket, expression: &str| -> Result<Value, Failure> {
            let result = socket.cdp(
                s,
                "Runtime.evaluate",
                json!({ "expression": expression, "awaitPromise": true, "returnByValue": true }),
            )?;
            if let Some(error) = result.get("exceptionDetails") {
                let text = error["exception"]["description"].as_str().or(error["text"].as_str()).unwrap_or("script error");
                return Err(failed(format!("browser script: {}", text.lines().next().unwrap_or(text))));
            }
            Ok(result)
        };
        if page.full {
            evaluate(socket, SCROLL_THROUGH)?;
        }
        for step in &page.steps {
            let done = match step {
                Step::Wait(ms) => {
                    std::thread::sleep(Duration::from_millis(*ms));
                    Ok(())
                }
                Step::Eval(js) => evaluate(socket, js).map(drop),
                Step::Click(selector) | Step::Hover(selector) => {
                    evaluate(socket, &Step::locate(selector)).and_then(|found| {
                        let at = &found["result"]["value"];
                        let (x, y) = (at[0].as_f64().unwrap_or(0.0), at[1].as_f64().unwrap_or(0.0));
                        let mouse = |socket: &mut Socket, kind: &str| {
                            socket.cdp(
                                s,
                                "Input.dispatchMouseEvent",
                                json!({ "type": kind, "x": x, "y": y, "button": "left", "clickCount": 1 }),
                            )
                        };
                        mouse(socket, "mouseMoved")?;
                        if matches!(step, Step::Click(_)) {
                            mouse(socket, "mousePressed")?;
                            mouse(socket, "mouseReleased")?;
                        }
                        std::thread::sleep(SETTLE);
                        Ok(())
                    })
                }
            };
            done.map_err(|e| step_failed(step, e))?;
        }
        let content = if page.full {
            let metrics = socket.cdp(s, "Page.getLayoutMetrics", json!({}))?;
            metrics["cssContentSize"]["height"].as_f64().unwrap_or(height as f64)
        } else {
            height as f64
        };
        let (total, truncated) = extent(page, content);
        // The first screen is where the page is scrolled to (a step may have scrolled it).
        let top = if page.full {
            0.0
        } else {
            evaluate(socket, "scrollY")?["result"]["value"].as_f64().unwrap_or(0.0)
        };
        let image = in_slices(page, total, |y, h| {
            let shot = socket.cdp(
                s,
                "Page.captureScreenshot",
                json!({
                    "format": "png",
                    "captureBeyondViewport": page.full,
                    "clip": { "x": 0, "y": top + y, "width": width, "height": h, "scale": 1 },
                }),
            )?;
            decode(&shot["data"])
        })?;
        let about = evaluate(socket, "[document.title, location.href]")?;
        let about = &about["result"]["value"];
        Ok(Shot {
            image,
            title: about[0].as_str().unwrap_or_default().to_owned(),
            url: about[1].as_str().unwrap_or(&page.url).to_owned(),
            browser: PathBuf::new(),
            truncated,
            slow: !quiet,
            signed_in: false,
        })
    }

    fn take_firefox(&mut self, page: &Page, context: &Value) -> Result<Shot, Failure> {
        let socket = &mut self.socket;
        let (width, height) = page.viewport;
        socket.bidi(
            "browsingContext.setViewport",
            json!({ "context": context, "viewport": { "width": width, "height": height }, "devicePixelRatio": page.scale }),
        )?;
        socket
            .bidi("browsingContext.navigate", json!({ "context": context, "url": page.url, "wait": "complete" }))
            .map_err(|e| unreachable(page, e))?;

        // Loaded; now the network quiet: no request of this tab open for half a second, or out of time.
        let deadline = Instant::now() + LOAD_TIMEOUT;
        let mut open: HashSet<String> = HashSet::new();
        let mut last = Instant::now();
        let track = |event: &Value, open: &mut HashSet<String>| {
            if event["params"]["context"] != *context {
                return false;
            }
            let id = event["params"]["request"]["request"].as_str().unwrap_or_default().to_owned();
            match event["method"].as_str() {
                Some("network.beforeRequestSent") => open.insert(id),
                Some("network.responseCompleted" | "network.fetchError") => open.remove(&id),
                _ => return false,
            };
            true
        };
        for event in std::mem::take(&mut socket.events) {
            track(&event, &mut open);
        }
        let quiet = loop {
            if open.is_empty() && last.elapsed() >= QUIET {
                break true;
            }
            if Instant::now() >= deadline {
                break false;
            }
            if let Some(event) = socket.receive()? {
                if track(&event, &mut open) {
                    last = Instant::now();
                }
            }
        };
        std::thread::sleep(page.wait);

        let evaluate = |socket: &mut Socket, expression: &str| bidi_evaluate(socket, context, expression);
        evaluate(socket, HIDE_SCROLLBARS)?;
        if page.full {
            evaluate(socket, SCROLL_THROUGH)?;
        }
        for step in &page.steps {
            let done = match step {
                Step::Wait(ms) => {
                    std::thread::sleep(Duration::from_millis(*ms));
                    Ok(())
                }
                Step::Eval(js) => evaluate(socket, js).map(drop),
                Step::Click(selector) | Step::Hover(selector) => {
                    evaluate(socket, &Step::locate(selector)).and_then(|found| {
                        let n = |i: usize| found["value"][i]["value"].as_f64().unwrap_or(0.0).round() as i64;
                        let mut actions = vec![json!({ "type": "pointerMove", "x": n(0), "y": n(1) })];
                        if matches!(step, Step::Click(_)) {
                            actions.push(json!({ "type": "pointerDown", "button": 0 }));
                            actions.push(json!({ "type": "pointerUp", "button": 0 }));
                        }
                        socket.bidi(
                            "input.performActions",
                            json!({
                                "context": context,
                                "actions": [{ "type": "pointer", "id": "mouse", "parameters": { "pointerType": "mouse" }, "actions": actions }],
                            }),
                        )?;
                        std::thread::sleep(SETTLE);
                        Ok(())
                    })
                }
            };
            done.map_err(|e| step_failed(step, e))?;
        }
        let content = if page.full {
            evaluate(socket, PAGE_HEIGHT)?["value"].as_f64().unwrap_or(height as f64)
        } else {
            height as f64
        };
        let about = evaluate(socket, "[document.title, location.href]")?;
        let text = |i: usize| about["value"][i]["value"].as_str().map(str::to_owned);
        let (title, url) = (text(0).unwrap_or_default(), text(1).unwrap_or_else(|| page.url.clone()));

        let (total, truncated) = extent(page, content);
        let image = in_slices(page, total, |y, h| {
            let shot = socket.bidi(
                "browsingContext.captureScreenshot",
                json!({
                    "context": context,
                    "origin": if page.full { "document" } else { "viewport" },
                    "format": { "type": "image/png" },
                    "clip": { "type": "box", "x": 0, "y": y, "width": width, "height": h },
                }),
            )?;
            decode(&shot["data"])
        })?;
        Ok(Shot { image, title, url, browser: PathBuf::new(), truncated, slow: !quiet, signed_in: false })
    }
}

/// Opens `url` in a normal window of the browser, on editStudio's own profile
/// for it, for the person to sign in; returns when they close the window.
/// Later captures with that browser start from a copy of the profile.
pub fn login(url: &str, browser: Option<PathBuf>, timeout: Duration) -> Result<Value, Failure> {
    let path = find_browser(browser)?;
    let dir = signed_in_dir(&path).ok_or_else(|| Failure::io("no folder for browser profiles (LOCALAPPDATA/HOME unset)"))?;
    std::fs::create_dir_all(&dir).map_err(|e| Failure::io(format!("{}: {e}", dir.display())))?;
    let mut command = Command::new(&path);
    match kind_of(&path) {
        Kind::Firefox => {
            std::fs::write(dir.join("user.js"), FIREFOX_PREFS).map_err(|e| Failure::io(format!("{}: {e}", dir.display())))?;
            // --wait-for-browser: on Windows the first firefox.exe hands over and exits.
            command.args(["--no-remote", "--new-instance", "--wait-for-browser", "--profile"]).arg(&dir);
        }
        Kind::Chromium => {
            command.arg(format!("--user-data-dir={}", dir.display())).args(["--no-first-run", "--no-default-browser-check"]);
        }
    }
    let mut child = command
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| not_started(&path, e))?;
    let start = Instant::now();
    loop {
        if matches!(child.try_wait(), Ok(Some(_))) {
            break;
        }
        if start.elapsed() > timeout {
            return Err(Failure::new(
                "timeout",
                7,
                "the sign-in window is still open: close it when signed in, then run login again or capture",
            ));
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    Ok(json!({ "browser": path.display().to_string(), "profile": dir.display().to_string(), "signedIn": true }))
}

/// Deletes the sign-ins `login` kept for the browser.
pub fn forget(browser: Option<PathBuf>) -> Result<Value, Failure> {
    let path = find_browser(browser)?;
    let dir = signed_in_dir(&path).ok_or_else(|| Failure::io("no folder for browser profiles"))?;
    let existed = dir.is_dir();
    if existed {
        std::fs::remove_dir_all(&dir).map_err(|e| Failure::io(format!("{}: {e} (is its sign-in window still open?)", dir.display())))?;
    }
    Ok(json!({ "browser": path.display().to_string(), "forgotten": existed }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_browser_keeps_one_sign_in_folder_however_its_path_is_written() {
        let exe = std::env::current_exe().unwrap();
        let other = PathBuf::from(exe.to_string_lossy().replace('\\', "/").to_uppercase());
        if cfg!(windows) {
            assert_eq!(signed_in_dir(&exe), signed_in_dir(&other));
        }
        assert_ne!(signed_in_dir(&exe), signed_in_dir(Path::new("/elsewhere/firefox")));
    }

    #[test]
    fn firefox_and_its_forks_are_driven_over_bidi() {
        assert_eq!(kind_of(Path::new(r"C:\Program Files\Mozilla Firefox\firefox.exe")), Kind::Firefox);
        assert_eq!(kind_of(Path::new("/usr/bin/librewolf")), Kind::Firefox);
        assert_eq!(kind_of(Path::new(r"C:\Program Files\imput\Helium\Application\chrome.exe")), Kind::Chromium);
        assert_eq!(kind_of(Path::new("/usr/bin/microsoft-edge")), Kind::Chromium);
    }
}
