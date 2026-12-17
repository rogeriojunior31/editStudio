//! Web pages by URL: a headless Edge or Chrome, driven over the DevTools
//! protocol, loads the page and takes it whole (not only what fits on screen).

use crate::out::Failure;
use base64::Engine;
use image::RgbaImage;
use serde_json::{json, Value};
use std::io::ErrorKind;
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

/// The page and how to take it.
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
}

pub struct Shot {
    pub image: RgbaImage,
    pub url: String,
    pub title: String,
    /// The page was taller than one capture can hold and was cut at the bottom.
    pub truncated: bool,
    /// The page was still loading when the time ran out.
    pub slow: bool,
}

/// Longest the page may take to load before it is taken as it is.
const LOAD_TIMEOUT: Duration = Duration::from_secs(30);
/// Tallest capture, in device pixels: GPU textures stop there.
const MAX_HEIGHT: f64 = 16384.0;

fn failed(message: impl Into<String>) -> Failure {
    Failure::new("page_failed", 3, message)
}

fn browser_missing() -> Failure {
    Failure::new(
        "browser_not_found",
        3,
        "no Edge, Chrome or Chromium found to load the page: pass --browser <path> or set EDITSTUDIO_BROWSER",
    )
}

/// Edge or Chrome: the one given, else the usual install places.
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
        // Where installers register them (Edge, Chrome, Brave and other Chromium browsers).
        for exe in ["msedge.exe", "chrome.exe", "brave.exe"] {
            for hive in ["HKCU", "HKLM"] {
                candidates.extend(registered(&format!(r"{hive}\SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{exe}")));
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
        // Windows 11 ships Edge's engine even where Edge itself was removed.
        candidates.extend(newest_edge_core(&x86.join(r"Microsoft\EdgeCore")));
    } else if cfg!(target_os = "macos") {
        for app in ["Google Chrome", "Microsoft Edge", "Chromium"] {
            candidates.push(PathBuf::from(format!("/Applications/{app}.app/Contents/MacOS/{app}")));
        }
    } else if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            for name in ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "microsoft-edge"] {
                candidates.push(dir.join(name));
            }
        }
    }
    candidates.into_iter().find(|p| p.is_file()).ok_or_else(browser_missing)
}

/// The browser `capture --url` would use, for `doctor`.
pub fn installed_browser() -> Option<String> {
    find_browser(None).ok().map(|p| p.display().to_string())
}

/// The program a Windows "App Paths" registry key points to.
fn registered(key: &str) -> Option<PathBuf> {
    let out = Command::new("reg").args(["query", key, "/ve"]).stderr(Stdio::null()).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    // "    (Default)    REG_SZ    C:\...\chrome.exe" (the label is localized).
    let value = text.lines().find_map(|line| line.split_once("REG_SZ").map(|(_, v)| v.trim()))?;
    Some(PathBuf::from(value.trim_matches('"')))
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

fn launch(path: &Path, viewport: (u32, u32)) -> Result<(Browser, String), Failure> {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let profile = std::env::temp_dir().join(format!("editstudio-browser-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&profile).map_err(|e| Failure::io(format!("{}: {e}", profile.display())))?;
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
        .map_err(|e| failed(format!("could not start {}: {e}", path.display())))?;
    let browser = Browser { child, profile };
    // The browser writes the port it picked, and its endpoint, to this file.
    let file = browser.profile.join("DevToolsActivePort");
    let start = Instant::now();
    loop {
        if let Ok(text) = std::fs::read_to_string(&file) {
            let mut lines = text.lines();
            if let (Some(port), Some(endpoint)) = (lines.next(), lines.next()) {
                let url = format!("ws://127.0.0.1:{}{}", port.trim(), endpoint.trim());
                return Ok((browser, url));
            }
        }
        if start.elapsed() > Duration::from_secs(20) {
            return Err(failed(format!("{} started but did not open its DevTools port", path.display())));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// One DevTools connection: commands answered in order, events kept for later.
struct Cdp {
    ws: WebSocket<MaybeTlsStream<TcpStream>>,
    next: u64,
    events: Vec<Value>,
}

impl Cdp {
    fn connect(url: &str) -> Result<Self, Failure> {
        let (ws, _) = tungstenite::connect(url).map_err(|e| failed(format!("DevTools connection: {e}")))?;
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

    fn call(&mut self, session: Option<&str>, method: &str, params: Value) -> Result<Value, Failure> {
        let id = self.next;
        self.next += 1;
        let mut message = json!({ "id": id, "method": method, "params": params });
        if let Some(session) = session {
            message["sessionId"] = json!(session);
        }
        self.ws
            .send(Message::Text(message.to_string().into()))
            .map_err(|e| failed(format!("DevTools {method}: {e}")))?;
        let deadline = Instant::now() + LOAD_TIMEOUT;
        while Instant::now() < deadline {
            let Some(reply) = self.receive()? else { continue };
            if reply["id"].as_u64() == Some(id) {
                if let Some(error) = reply.get("error") {
                    return Err(failed(format!("DevTools {method}: {}", error["message"].as_str().unwrap_or("error"))));
                }
                return Ok(reply["result"].clone());
            }
            if reply.get("method").is_some() {
                self.events.push(reply);
            }
        }
        Err(failed(format!("DevTools {method}: no answer")))
    }

    /// Waits for an event that `wanted` accepts; false when `until` passes first.
    fn wait_for(&mut self, until: Instant, wanted: impl Fn(&Value) -> bool) -> Result<bool, Failure> {
        if let Some(i) = self.events.iter().position(&wanted) {
            self.events.drain(..=i);
            return Ok(true);
        }
        self.events.clear();
        while Instant::now() < until {
            if let Some(event) = self.receive()? {
                if wanted(&event) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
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

pub fn take(page: &Page) -> Result<Shot, Failure> {
    let path = find_browser(page.browser.clone())?;
    let (_browser, endpoint) = launch(&path, page.viewport)?;
    let mut cdp = Cdp::connect(&endpoint)?;

    let target = cdp.call(None, "Target.createTarget", json!({ "url": "about:blank" }))?;
    let attached = cdp.call(None, "Target.attachToTarget", json!({ "targetId": target["targetId"], "flatten": true }))?;
    let session = attached["sessionId"].as_str().ok_or_else(|| failed("DevTools: no page session"))?.to_owned();
    let s = Some(session.as_str());
    cdp.call(s, "Page.enable", json!({}))?;
    cdp.call(s, "Page.setLifecycleEventsEnabled", json!({ "enabled": true }))?;
    let (width, height) = page.viewport;
    cdp.call(
        s,
        "Emulation.setDeviceMetricsOverride",
        json!({ "width": width, "height": height, "deviceScaleFactor": page.scale, "mobile": false }),
    )?;

    let navigation = cdp.call(s, "Page.navigate", json!({ "url": page.url }))?;
    if let Some(error) = navigation["errorText"].as_str().filter(|e| !e.is_empty()) {
        return Err(failed(format!("{} could not be opened: {error}", page.url)).with("url", page.url.clone()));
    }
    // Loaded and the network quiet (no requests for half a second), or out of time.
    let loader = navigation["loaderId"].clone();
    let deadline = Instant::now() + LOAD_TIMEOUT;
    let quiet = cdp.wait_for(deadline, |e| {
        e["sessionId"].as_str() == s
            && e["method"] == "Page.lifecycleEvent"
            && e["params"]["name"] == "networkIdle"
            && (loader.is_null() || e["params"]["loaderId"] == loader)
    })?;
    std::thread::sleep(page.wait);

    let height_css = if page.full {
        cdp.call(s, "Runtime.evaluate", json!({ "expression": SCROLL_THROUGH, "awaitPromise": true }))?;
        let metrics = cdp.call(s, "Page.getLayoutMetrics", json!({}))?;
        let content = &metrics["cssContentSize"];
        content["height"].as_f64().unwrap_or(height as f64).ceil().max(height as f64)
    } else {
        height as f64
    };
    let tallest = (MAX_HEIGHT / page.scale).floor();
    let truncated = height_css > tallest;
    let clip_height = height_css.min(tallest);

    let shot = cdp.call(
        s,
        "Page.captureScreenshot",
        json!({
            "format": "png",
            "captureBeyondViewport": page.full,
            "clip": { "x": 0, "y": 0, "width": width, "height": clip_height, "scale": 1 },
        }),
    )?;
    let png = base64::engine::general_purpose::STANDARD
        .decode(shot["data"].as_str().unwrap_or_default())
        .map_err(|e| failed(format!("DevTools screenshot: {e}")))?;
    let image = image::load_from_memory(&png).map_err(|e| failed(format!("DevTools screenshot: {e}")))?.to_rgba8();

    let about = cdp.call(
        s,
        "Runtime.evaluate",
        json!({ "expression": "[document.title, location.href]", "returnByValue": true }),
    )?;
    let about = &about["result"]["value"];
    let _ = cdp.call(None, "Browser.close", json!({}));
    Ok(Shot {
        image,
        title: about[0].as_str().unwrap_or_default().to_owned(),
        url: about[1].as_str().unwrap_or(&page.url).to_owned(),
        truncated,
        slow: !quiet,
    })
}
