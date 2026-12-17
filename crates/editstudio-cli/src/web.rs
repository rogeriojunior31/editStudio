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
}

impl Page {
    /// These settings, for another URL.
    pub fn at(&self, url: &str) -> Page {
        Page { url: url.to_owned(), ..self.clone() }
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
    if page.theme != Theme::System {
        source["theme"] = json!(if page.theme == Theme::Dark { "dark" } else { "light" });
    }
    if shot.truncated {
        source["truncated"] = json!("the page is taller than one capture holds: the bottom was cut");
    }
    if shot.slow {
        source["stillLoading"] = json!("the page was still loading after 30 s; taken as it was");
    }
    source
}

/// The context a page keeps: where it came from, for the agent reading feedback.
pub fn context(shot: &Shot) -> Value {
    json!({ "url": shot.url, "title": shot.title })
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
}

/// Longest the page may take to load before it is taken as it is.
const LOAD_TIMEOUT: Duration = Duration::from_secs(30);
/// The network counts as done after this long with no request open.
const QUIET: Duration = Duration::from_millis(500);
/// Tallest capture, in device pixels: GPU textures stop there.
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
    Some(json!({ "path": path.display().to_string(), "kind": kind }))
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

fn new_profile() -> Result<PathBuf, Failure> {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let profile = std::env::temp_dir().join(format!("editstudio-browser-{}-{nanos}", std::process::id()));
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

/// Scrolls the page to the bottom a screen at a time, so lazy images load, then back up.
const SCROLL_THROUGH: &str = "(async () => {
  const pause = ms => new Promise(r => setTimeout(r, ms));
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

/// Height to take in CSS pixels, and whether the page is taller than that.
fn clip_height(page: &Page, content: f64) -> (f64, bool) {
    let height = if page.full { content.ceil().max(page.viewport.1 as f64) } else { page.viewport.1 as f64 };
    let tallest = (MAX_HEIGHT / page.scale).floor();
    (height.min(tallest), height > tallest)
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

pub fn take(page: &Page) -> Result<Shot, Failure> {
    let path = find_browser(page.browser.clone())?;
    let mut shot = match kind_of(&path) {
        Kind::Chromium => take_chromium(page, &path)?,
        Kind::Firefox => take_firefox(page, &path)?,
    };
    shot.browser = path;
    Ok(shot)
}

fn take_chromium(page: &Page, path: &Path) -> Result<Shot, Failure> {
    let profile = new_profile()?;
    let child = Command::new(path)
        .arg("--headless=new")
        .arg("--remote-debugging-port=0")
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg(format!("--window-size={},{}", page.viewport.0, page.viewport.1))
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
    let _browser = Browser { child, profile: profile.clone() };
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
    let mut socket = Socket::connect(&endpoint)?;

    let target = socket.cdp(None, "Target.createTarget", json!({ "url": "about:blank" }))?;
    let attached = socket.cdp(None, "Target.attachToTarget", json!({ "targetId": target["targetId"], "flatten": true }))?;
    let session = attached["sessionId"].as_str().ok_or_else(|| failed("browser: no page session"))?.to_owned();
    let s = Some(session.as_str());
    socket.cdp(s, "Page.enable", json!({}))?;
    socket.cdp(s, "Page.setLifecycleEventsEnabled", json!({ "enabled": true }))?;
    let (width, height) = page.viewport;
    socket.cdp(
        s,
        "Emulation.setDeviceMetricsOverride",
        json!({ "width": width, "height": height, "deviceScaleFactor": page.scale, "mobile": false }),
    )?;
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

    let evaluate = |socket: &mut Socket, expression: &str| {
        socket.cdp(s, "Runtime.evaluate", json!({ "expression": expression, "awaitPromise": true, "returnByValue": true }))
    };
    let content = if page.full {
        evaluate(&mut socket, SCROLL_THROUGH)?;
        let metrics = socket.cdp(s, "Page.getLayoutMetrics", json!({}))?;
        metrics["cssContentSize"]["height"].as_f64().unwrap_or(height as f64)
    } else {
        height as f64
    };
    let (clip, truncated) = clip_height(page, content);
    let shot = socket.cdp(
        s,
        "Page.captureScreenshot",
        json!({
            "format": "png",
            "captureBeyondViewport": page.full,
            "clip": { "x": 0, "y": 0, "width": width, "height": clip, "scale": 1 },
        }),
    )?;
    let image = decode(&shot["data"])?;
    let about = evaluate(&mut socket, "[document.title, location.href]")?;
    let about = &about["result"]["value"];
    let _ = socket.cdp(None, "Browser.close", json!({}));
    Ok(Shot {
        image,
        title: about[0].as_str().unwrap_or_default().to_owned(),
        url: about[1].as_str().unwrap_or(&page.url).to_owned(),
        browser: PathBuf::new(),
        truncated,
        slow: !quiet,
    })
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

fn take_firefox(page: &Page, path: &Path) -> Result<Shot, Failure> {
    let profile = new_profile()?;
    let mut prefs = FIREFOX_PREFS.to_owned();
    if page.theme != Theme::System {
        // 0 dark, 1 light: what pages see as prefers-color-scheme.
        let value = if page.theme == Theme::Dark { 0 } else { 1 };
        prefs.push_str(&format!("user_pref(\"layout.css.prefers-color-scheme.content-override\", {value});\n"));
    }
    std::fs::write(profile.join("user.js"), prefs).map_err(|e| Failure::io(format!("{}: {e}", profile.display())))?;
    let mut child = Command::new(path)
        .args(["--headless", "--no-remote", "--profile"])
        .arg(&profile)
        .args(["--remote-debugging-port", "0"])
        .arg(format!("--window-size={},{}", page.viewport.0, page.viewport.1))
        .arg("about:blank")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| not_started(path, e))?;
    // Firefox says where it listens on stderr: "WebDriver BiDi listening on ws://127.0.0.1:PORT".
    let stderr = child.stderr.take();
    let _browser = Browser { child, profile };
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

    let tree = socket.bidi("browsingContext.getTree", json!({}))?;
    let context = tree["contexts"][0]["context"].clone();
    if context.is_null() {
        return Err(failed("browser: no page to load into"));
    }
    let (width, height) = page.viewport;
    socket.bidi(
        "browsingContext.setViewport",
        json!({ "context": context, "viewport": { "width": width, "height": height }, "devicePixelRatio": page.scale }),
    )?;
    socket.bidi(
        "session.subscribe",
        json!({ "events": ["network.beforeRequestSent", "network.responseCompleted", "network.fetchError"] }),
    )?;
    socket
        .bidi("browsingContext.navigate", json!({ "context": context, "url": page.url, "wait": "complete" }))
        .map_err(|e| unreachable(page, e))?;

    // Loaded; now the network quiet: no request open for half a second, or out of time.
    let deadline = Instant::now() + LOAD_TIMEOUT;
    let mut open: HashSet<String> = HashSet::new();
    let mut last = Instant::now();
    let track = |event: &Value, open: &mut HashSet<String>| {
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
    socket.bidi("session.unsubscribe", json!({ "events": ["network"] })).ok();
    std::thread::sleep(page.wait);

    let mut evaluate = |expression: &str| -> Result<Value, Failure> {
        let result = socket.bidi(
            "script.evaluate",
            json!({ "expression": expression, "target": { "context": context }, "awaitPromise": true }),
        )?;
        if result["type"] == "exception" {
            let text = result["exceptionDetails"]["text"].as_str().unwrap_or("script error");
            return Err(failed(format!("browser script: {text}")));
        }
        Ok(result["result"].clone())
    };
    evaluate(HIDE_SCROLLBARS)?;
    let content = if page.full {
        evaluate(SCROLL_THROUGH)?;
        evaluate(PAGE_HEIGHT)?["value"].as_f64().unwrap_or(height as f64)
    } else {
        height as f64
    };
    let about = evaluate("[document.title, location.href]")?;
    let text = |i: usize| about["value"][i]["value"].as_str().map(str::to_owned);
    let (title, url) = (text(0).unwrap_or_default(), text(1).unwrap_or_else(|| page.url.clone()));

    let (clip, truncated) = clip_height(page, content);
    let shot = socket.bidi(
        "browsingContext.captureScreenshot",
        json!({
            "context": context,
            "origin": if page.full { "document" } else { "viewport" },
            "format": { "type": "image/png" },
            "clip": { "type": "box", "x": 0, "y": 0, "width": width, "height": clip },
        }),
    )?;
    let image = decode(&shot["data"])?;
    let _ = socket.bidi("browser.close", json!({}));
    Ok(Shot { image, title, url, browser: PathBuf::new(), truncated, slow: !quiet })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn firefox_and_its_forks_are_driven_over_bidi() {
        assert_eq!(kind_of(Path::new(r"C:\Program Files\Mozilla Firefox\firefox.exe")), Kind::Firefox);
        assert_eq!(kind_of(Path::new("/usr/bin/librewolf")), Kind::Firefox);
        assert_eq!(kind_of(Path::new(r"C:\Program Files\imput\Helium\Application\chrome.exe")), Kind::Chromium);
        assert_eq!(kind_of(Path::new("/usr/bin/microsoft-edge")), Kind::Chromium);
    }
}
