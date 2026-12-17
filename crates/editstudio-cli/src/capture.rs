//! Screenshots for agents: `windows` lists what can be captured, `capture`
//! writes a PNG of a monitor, a window or a web page, optionally cropped.

use crate::out::{absolute, must_not_exist, Failure, Outcome};
use editstudio_core::Rect;
use serde_json::{json, Value};
use std::path::Path;
use xcap::{Monitor, Window};

fn unavailable(e: impl std::fmt::Display) -> Failure {
    Failure::new("capture_unavailable", 3, format!("screen capture failed: {e}"))
}

fn window_json(w: &Window) -> Value {
    json!({
        "id": w.id().ok(),
        "title": w.title().unwrap_or_default(),
        "app": w.app_name().unwrap_or_default(),
        "pid": w.pid().ok(),
        "rect": { "x": w.x().unwrap_or(0), "y": w.y().unwrap_or(0), "w": w.width().unwrap_or(0), "h": w.height().unwrap_or(0) },
        "focused": w.is_focused().unwrap_or(false),
    })
}

/// Windows that can be captured: visible, not minimized, with a title.
fn visible_windows() -> Result<Vec<Window>, Failure> {
    Ok(Window::all()
        .map_err(unavailable)?
        .into_iter()
        .filter(|w| !w.is_minimized().unwrap_or(true))
        .filter(|w| w.width().unwrap_or(0) > 1 && w.height().unwrap_or(0) > 1)
        .filter(|w| !w.title().unwrap_or_default().trim().is_empty())
        .collect())
}

pub fn windows() -> Outcome {
    let monitors: Vec<Value> = Monitor::all()
        .map_err(unavailable)?
        .iter()
        .enumerate()
        .map(|(i, m)| {
            json!({
                "index": i + 1,
                "name": m.name().unwrap_or_default(),
                "primary": m.is_primary().unwrap_or(false),
                "rect": { "x": m.x().unwrap_or(0), "y": m.y().unwrap_or(0), "w": m.width().unwrap_or(0), "h": m.height().unwrap_or(0) },
                "scale": m.scale_factor().unwrap_or(1.0),
            })
        })
        .collect();
    let windows: Vec<Value> = visible_windows()?.iter().map(window_json).collect();
    Ok(json!({ "monitors": monitors, "windows": windows }))
}

pub enum Subject {
    /// 1-based monitor index; `None` is the primary monitor.
    Monitor(Option<usize>),
    /// Window id, or a case-insensitive part of its title or app name.
    Window(String),
    /// A web page, loaded in a headless browser.
    Url(crate::web::Page),
}

fn find_window(query: &str) -> Result<Window, Failure> {
    let all = visible_windows()?;
    if let Ok(id) = query.parse::<u32>() {
        if let Some(w) = all.iter().find(|w| w.id().ok() == Some(id)) {
            return Ok(w.clone());
        }
    }
    let needle = query.to_lowercase();
    let matches: Vec<&Window> = all
        .iter()
        .filter(|w| {
            w.title().unwrap_or_default().to_lowercase().contains(&needle)
                || w.app_name().unwrap_or_default().to_lowercase().contains(&needle)
        })
        .collect();
    match matches.as_slice() {
        [one] => Ok((*one).clone()),
        [] => Err(Failure::not_found(format!("no visible window matches {query:?}: see `editstudio windows`"))),
        many => {
            // Several windows of one app: the focused one, else the top of the stack, is the obvious pick only when unique.
            if let Some(focused) = many.iter().find(|w| w.is_focused().unwrap_or(false)) {
                return Ok((*focused).clone());
            }
            let list: Vec<Value> = many.iter().map(|w| window_json(w)).collect();
            Err(Failure::invalid(format!("{} windows match {query:?}: pass a window id", many.len())).with("windows", list))
        }
    }
}

pub fn capture(subject: Subject, crop: Option<Rect>, output: &Path, overwrite: bool) -> Outcome {
    if !overwrite {
        must_not_exist(output)?;
    }
    if output.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() != Some("png") {
        return Err(Failure::invalid("--output must be a .png file"));
    }
    let mut context = None;
    let (image, ratio, source) = match subject {
        Subject::Monitor(index) => {
            let monitors = Monitor::all().map_err(unavailable)?;
            let monitor = match index {
                Some(i) => monitors.get(i.wrapping_sub(1)).cloned().ok_or_else(|| {
                    Failure::not_found(format!("no monitor {i}: there are {}", monitors.len()))
                })?,
                None => monitors
                    .iter()
                    .find(|m| m.is_primary().unwrap_or(false))
                    .or(monitors.first())
                    .cloned()
                    .ok_or_else(|| unavailable("no monitor found"))?,
            };
            let image = monitor.capture_image().map_err(unavailable)?;
            let ratio = monitor.scale_factor().unwrap_or(1.0);
            (image, ratio, json!({ "monitor": monitor.name().unwrap_or_default() }))
        }
        Subject::Window(query) => {
            let window = find_window(&query)?;
            let image = window.capture_image().map_err(unavailable)?;
            let ratio = window.current_monitor().and_then(|m| m.scale_factor()).unwrap_or(1.0);
            (image, ratio, json!({ "window": window_json(&window) }))
        }
        Subject::Url(page) => {
            let shot = crate::web::take(&page)?;
            context = Some(json!({ "url": shot.url, "title": shot.title }));
            let mut source = json!({
                "url": page.url,
                "viewport": { "w": page.viewport.0, "h": page.viewport.1 },
                "fullPage": page.full,
                "browser": shot.browser.display().to_string(),
            });
            if shot.truncated {
                source["truncated"] = json!("the page is taller than one capture holds: the bottom was cut");
            }
            if shot.slow {
                source["stillLoading"] = json!("the page was still loading after 30 s; taken as it was");
            }
            (shot.image, page.scale as f32, source)
        }
    };
    let image = match crop {
        None => image,
        Some(r) => {
            let full = Rect::new(0, 0, image.width() as i32, image.height() as i32);
            let r = r.intersect(&full);
            if r.is_empty() {
                return Err(Failure::invalid(format!("--crop is outside the {}x{} capture", full.w, full.h)));
            }
            image::imageops::crop_imm(&image, r.x as u32, r.y as u32, r.w as u32, r.h as u32).to_image()
        }
    };
    if let Some(dir) = output.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| Failure::io(format!("{}: {e}", dir.display())))?;
    }
    image.save(output).map_err(|e| Failure::io(format!("{}: {e}", output.display())))?;
    Ok(json!({
        "image": absolute(output)?,
        "size": { "w": image.width(), "h": image.height() },
        // Pass to `new`/`add --pixel-ratio` so coordinates map back to logical pixels.
        "pixelRatio": ((ratio as f64) * 100.0).round() / 100.0,
        "source": source,
        // Pass to `add --context` so the feedback says which page this was.
        "context": context,
    }))
}
