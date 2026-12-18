//! Projects and review rounds: new, add, remove, status, detect, review, wait,
//! export, submit, cancel, open, doctor.

use crate::out::{absolute, must_not_exist, not_exportable, Failure, Outcome};
use editstudio_core::animation::Animation;
use editstudio_core::feedback::export_review_with;
use editstudio_core::project::{load_project, save_project, PROJECT_FILE};
use editstudio_core::review::{valid_page_id, MAX_PAGES};
use editstudio_core::session::{cancel_session, expire_session, read_session, start_session, submit_session, Session, SessionStatus};
use editstudio_core::session::{heartbeat, read_waiter, waited_on};
use editstudio_core::{detect_blocks, Page, PreviousPage, Rect, Review, MAX_PIXELS};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const MAX_INPUT_BYTES: u64 = 48 * 1024 * 1024;

pub fn load_image(path: &Path) -> Result<image::RgbaImage, Failure> {
    let meta = std::fs::metadata(path).map_err(|e| Failure::not_found(format!("{}: {e}", path.display())))?;
    if meta.len() > MAX_INPUT_BYTES {
        return Err(Failure::invalid(format!("{} is larger than 48 MiB", path.display())));
    }
    let image = image::open(path).map_err(|e| Failure::invalid(format!("{}: {e}", path.display())))?;
    if image.width() as i64 * image.height() as i64 > MAX_PIXELS {
        return Err(Failure::invalid(format!("{} has more than 32 million pixels", path.display())));
    }
    Ok(image.to_rgba8())
}

/// How to read a sprite sheet: `cell` is one frame's size; rows are clips.
#[derive(Clone, Default)]
pub struct Sheet {
    pub cell: Option<(u32, u32)>,
    pub fps: u32,
    pub clips: Vec<String>,
}

/// A page's image and, for a GIF or a sheet cut with `--grid`, its animation.
pub fn load_page_image(path: &Path, sheet: &Sheet) -> Result<(image::RgbaImage, Option<Animation>), Failure> {
    let gif = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("gif"));
    if gif {
        let meta = std::fs::metadata(path).map_err(|e| Failure::not_found(format!("{}: {e}", path.display())))?;
        if meta.len() > MAX_INPUT_BYTES {
            return Err(Failure::invalid(format!("{} is larger than 48 MiB", path.display())));
        }
        let bytes = std::fs::read(path).map_err(|e| Failure::not_found(format!("{}: {e}", path.display())))?;
        let name = sheet
            .clips
            .first()
            .cloned()
            .unwrap_or_else(|| path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "animation".into()));
        let (image, animation) =
            editstudio_core::animation::from_gif(&bytes, &name).map_err(|e| Failure::invalid(format!("{}: {e}", path.display())))?;
        return Ok((image, Some(animation)));
    }
    let image = load_image(path)?;
    let animation = match sheet.cell {
        Some(cell) => {
            if cell.0 > image.width() || cell.1 > image.height() {
                return Err(Failure::invalid(format!(
                    "--grid {}x{} is larger than the {}x{} image",
                    cell.0,
                    cell.1,
                    image.width(),
                    image.height()
                )));
            }
            Some(
                editstudio_core::animation::from_grid(&image, cell, sheet.fps, &sheet.clips)
                    .ok_or_else(|| Failure::invalid(format!("--grid: every {}x{} cell of {} is empty", cell.0, cell.1, path.display())))?,
            )
        }
        None => None,
    };
    Ok((image, animation))
}

/// A safe, unused page id from a file name: other characters become `-`.
pub fn id_from_path(path: &Path, taken: &[String]) -> String {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    id_from_name(&stem, taken)
}

/// A page id from a URL's route: `/` is `home`, `/settings/profile` is
/// `settings-profile`; a file URL goes by its file name.
pub fn id_from_url(url: &str, taken: &[String]) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    if url.to_ascii_lowercase().starts_with("file:") {
        let name = rest.rsplit('/').next().unwrap_or_default();
        return id_from_path(Path::new(name), taken);
    }
    let route = rest.split_once('/').map_or("", |(_, route)| route).trim_matches('/');
    // Server pages' extensions say nothing about the page: /docs/intro.html is docs-intro.
    let route = [".html", ".htm", ".php", ".aspx", ".jsp"].iter().find_map(|ext| route.strip_suffix(ext)).unwrap_or(route);
    let name = if route.is_empty() { "home".to_owned() } else { route.replace('/', "-") };
    id_from_name(&name, taken)
}

fn id_from_name(stem: &str, taken: &[String]) -> String {
    let mut base: String = stem
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '-' })
        .collect::<String>()
        .trim_start_matches('.')
        .chars()
        .take(120)
        .collect();
    if base.is_empty() {
        base = "page".into();
    }
    let mut id = base.clone();
    let mut n = 2;
    while taken.contains(&id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    id
}

fn checked_id(id: &str) -> Result<String, Failure> {
    if valid_page_id(id) {
        Ok(id.to_owned())
    } else {
        Err(Failure::invalid(format!("invalid page id {id:?}: use 1-128 of [A-Za-z0-9._-], not starting with '.'")))
    }
}

fn new_page(image: image::RgbaImage, id: String, title: String, animation: Option<Animation>) -> Page {
    let mut page = Page::new(image, title);
    page.id = id;
    page.animation = animation;
    page.candidates = detect_blocks(&image::DynamicImage::ImageRgba8(page.image.clone()));
    page
}

/// A page as the agent sees it; `image` is its screenshot in the saved project, to look at.
pub fn page_summary(project: &Path, page: &Page) -> Value {
    let mut v = json!({
        "id": page.id,
        "title": page.title,
        "image": editstudio_core::page_image(project, &page.id),
        "size": { "w": page.image.width(), "h": page.image.height() },
        "notes": page.notes.len(),
        "regions": page.candidates.len(),
        "pixelRatio": page.pixel_ratio,
        "hasFeedback": page.has_feedback(),
    });
    if page.removed {
        // The person took it out of the review: leave it out of later rounds.
        v["removed"] = json!(true);
    }
    if let Some(choice) = &page.choice {
        v["choice"] = json!(choice);
        if let Some(option) = &page.option {
            v["option"] = json!(option);
        }
        v["chosen"] = json!(page.chosen);
    }
    if let Some(animation) = &page.animation {
        // The agent sees what it set up: each clip's name and frame count.
        v["animation"] = json!(animation.clips.iter().map(|c| json!({ "name": c.name, "frames": c.frames.len() })).collect::<Vec<_>>());
    }
    v
}

/// The page a command acts on: the given id, or the only page.
pub fn page_index(review: &Review, id: Option<&str>) -> Result<usize, Failure> {
    match id {
        Some(id) => review.pages.iter().position(|p| p.id == id).ok_or_else(|| {
            let ids: Vec<&str> = review.pages.iter().map(|p| p.id.as_str()).collect();
            Failure::not_found(format!("no page {id:?}")).with("pages", ids)
        }),
        None if review.pages.len() == 1 => Ok(0),
        None => {
            let ids: Vec<&str> = review.pages.iter().map(|p| p.id.as_str()).collect();
            Err(Failure::invalid("the project has several pages: pass --page <id>").with("pages", ids))
        }
    }
}

/// Parses `[ID=]PATH[#TITLE]`.
fn page_spec(spec: &str, taken: &[String]) -> Result<(String, PathBuf, Option<String>), Failure> {
    let (rest, title) = match spec.rsplit_once('#') {
        Some((rest, title)) if !title.is_empty() && !Path::new(spec).exists() => (rest, Some(title.to_owned())),
        _ => (spec, None),
    };
    let (id, path) = match rest.split_once('=') {
        Some((id, path)) if !Path::new(rest).exists() => (checked_id(id)?, PathBuf::from(path)),
        _ => {
            let path = PathBuf::from(rest);
            (id_from_path(&path, taken), path)
        }
    };
    if taken.contains(&id) {
        return Err(Failure::invalid(format!("duplicate page id {id:?}")));
    }
    Ok((id, path, title))
}

/// A page about to be made: from an image file, or a web page loaded now.
#[derive(Clone)]
pub struct Loaded {
    image: image::RgbaImage,
    animation: Option<Animation>,
    /// From a web page: its URL and title, the browser's pixel ratio, its title.
    context: Option<Value>,
    pixel_ratio: Option<f64>,
    /// The page's own title, when it has one.
    pub title: Option<String>,
    /// How the web page was taken.
    capture: Option<Value>,
}

impl Loaded {
    /// An image file: PNG, JPEG, WebP, BMP, or a GIF that plays.
    pub fn from_file(path: &Path) -> Result<Loaded, Failure> {
        let (image, animation) = load_page_image(path, &Sheet::default())?;
        Ok(Loaded { image, animation, context: None, pixel_ratio: None, title: None, capture: None })
    }
}

pub fn load(target: &str, sheet: &Sheet, web: &crate::web::Page) -> Result<Loaded, Failure> {
    if crate::web::is_url(target) {
        let page = web.at(target.trim());
        return Ok(from_shot(&page, crate::web::take(&page)?));
    }
    let (image, animation) = load_page_image(Path::new(target), sheet)?;
    Ok(Loaded { image, animation, context: None, pixel_ratio: None, title: None, capture: None })
}

fn from_shot(page: &crate::web::Page, shot: crate::web::Shot) -> Loaded {
    Loaded {
        context: Some(crate::web::context(page, &shot)),
        pixel_ratio: Some(page.scale),
        title: Some(shot.title.trim().to_owned()).filter(|t| !t.is_empty()),
        capture: Some(crate::web::describe(page, &shot)),
        image: shot.image,
        animation: None,
    }
}

/// Loads each `(target, how)` like `load`, in order; the web pages all in one
/// browser start, a tab each, which is most of the time a page takes.
pub fn load_many(targets: &[(String, crate::web::Page)], sheet: &Sheet) -> Vec<Result<Loaded, Failure>> {
    let pages: Vec<crate::web::Page> =
        targets.iter().filter(|(target, _)| crate::web::is_url(target)).map(|(target, how)| how.at(target.trim())).collect();
    let mut shots = crate::web::take_all(&pages).into_iter().zip(pages);
    targets
        .iter()
        .map(|(target, how)| match crate::web::is_url(target) {
            true => match shots.next() {
                Some((shot, page)) => shot.map(|shot| from_shot(&page, shot)),
                None => Err(Failure::new("page_failed", 3, "the page was not taken")),
            },
            false => load(target, sheet, how),
        })
        .collect()
}

/// `URL` or `ID=URL`: a web page in `new --page`, else `None`.
fn url_spec(spec: &str) -> Option<(Option<&str>, &str)> {
    if crate::web::is_url(spec) {
        return Some((None, spec));
    }
    match spec.split_once('=') {
        Some((id, url)) if crate::web::is_url(url) && valid_page_id(id) => Some((Some(id), url)),
        _ => None,
    }
}

/// The name of a choice between options (`--choice`), or of an option
/// (`--option`): a few words.
pub fn checked_name(flag: &str, name: Option<String>) -> Result<Option<String>, Failure> {
    match name.map(|c| c.trim().to_owned()) {
        Some(c) if c.is_empty() || c.chars().count() > 80 => Err(Failure::invalid(format!("{flag} is a name of 1-80 characters"))),
        c => Ok(c),
    }
}

/// A choice and an option name, checked: an option belongs to a choice.
pub fn checked_choice(choice: Option<String>, option: Option<String>) -> Result<(Option<String>, Option<String>), Failure> {
    let (choice, option) = (checked_name("--choice", choice)?, checked_name("--option", option)?);
    if option.is_some() && choice.is_none() {
        return Err(Failure::invalid("--option names an option of a --choice: pass both"));
    }
    Ok((choice, option))
}

/// `choice`: every page is an option of it, for the person to pick one; with
/// `option`, the pages are together one option of it.
#[allow(clippy::too_many_arguments)]
pub fn new(
    project: &Path,
    title: String,
    specs: &[String],
    pixel_ratio: Option<f64>,
    choice: Option<String>,
    option: Option<String>,
    sheet: &Sheet,
    web: &crate::web::Settings,
) -> Outcome {
    let pixel_ratio = checked_ratio(pixel_ratio)?;
    let (choice, option) = checked_choice(choice, option)?;
    if project.join(PROJECT_FILE).exists() || project.read_dir().is_ok_and(|mut d| d.next().is_some()) {
        return Err(Failure::new("output_exists", 5, format!("{} already exists and is not empty", project.display())));
    }
    if specs.len() > MAX_PAGES {
        return Err(Failure::invalid(format!("at most {MAX_PAGES} pages")));
    }
    // Ids first (a URL on several devices is a page each), then the images:
    // web pages all load in one browser start.
    struct Plan {
        id: String,
        target: String,
        title: Option<String>,
        how: crate::web::Page,
    }
    let mut planned: Vec<Plan> = Vec::new();
    for spec in specs {
        let taken: Vec<String> = planned.iter().map(|p| p.id.clone()).collect();
        match url_spec(spec) {
            Some((id, url)) => {
                let base = id.map_or_else(|| id_from_url(url, &taken), str::to_owned);
                for how in web.pages_for(url) {
                    let id = match &how.device {
                        Some(device) => format!("{base}-{device}"),
                        None => base.clone(),
                    };
                    if taken.contains(&id) || planned.iter().any(|p| p.id == id) {
                        return Err(Failure::invalid(format!("duplicate page id {id:?}")));
                    }
                    planned.push(Plan { id, target: url.to_owned(), title: None, how });
                }
            }
            None => {
                let (id, path, title) = page_spec(spec, &taken)?;
                planned.push(Plan { id, target: path.to_string_lossy().into_owned(), title, how: web.page.clone() });
            }
        }
    }
    if planned.len() > MAX_PAGES {
        return Err(Failure::invalid(format!("at most {MAX_PAGES} pages")));
    }
    let targets: Vec<(String, crate::web::Page)> = planned.iter().map(|p| (p.target.clone(), p.how.clone())).collect();
    let mut review = Review { title, ..Default::default() };
    let mut captures = Vec::new();
    for (plan, loaded) in planned.into_iter().zip(load_many(&targets, sheet)) {
        let (id, title) = (plan.id, plan.title);
        let mut loaded = loaded?;
        if let Some(device) = &plan.how.device {
            loaded.title = Some(format!("{} · {device}", loaded.title.take().unwrap_or_else(|| id.clone())));
        }
        let title = title.or(loaded.title).unwrap_or_else(|| id.clone());
        let mut page = new_page(loaded.image, id, title, loaded.animation);
        page.pixel_ratio = pixel_ratio.or(loaded.pixel_ratio).unwrap_or(1.0);
        page.context = loaded.context;
        page.choice = choice.clone();
        page.option = option.clone();
        if let Some(capture) = loaded.capture {
            captures.push(json!({ "page": page.id, "capture": capture }));
        }
        review.pages.push(page);
    }
    save_project(&review, project)?;
    let root = absolute(project)?;
    let mut out = json!({ "project": root, "pages": review.pages.iter().map(|p| page_summary(&root, p)).collect::<Vec<_>>() });
    if !captures.is_empty() {
        out["captures"] = json!(captures);
    }
    Ok(out)
}

#[derive(Clone)]
pub struct AddArgs {
    pub id: Option<String>,
    pub title: Option<String>,
    pub replace: bool,
    pub context: Option<String>,
    pub after: Option<String>,
    pub pixel_ratio: Option<f64>,
    /// The page is an option of this choice (a replaced page keeps its own by default).
    pub choice: Option<String>,
    /// The option of `choice` the page belongs to, when an option spans pages.
    pub option: Option<String>,
    /// When the person last finished a review of this project, if ever.
    pub last_review: Option<String>,
}

/// What a replaced page keeps to compare against: the screenshot the person
/// last reviewed. Replacing again before they review keeps that one, so a
/// recapture in the same round does not hide the real "before".
fn previous_of(old: &Page, last_review: Option<&str>) -> Option<Box<PreviousPage>> {
    let reviewed = last_review.is_some_and(|at| at >= old.created_at.as_str());
    match &old.previous {
        Some(kept) if !reviewed => Some(kept.clone()),
        _ => Some(Box::new(PreviousPage { image: old.image.clone(), notes: old.notes.clone(), created_at: old.created_at.clone() })),
    }
}

/// Image pixels per logical pixel: 1 by default, 2 for a typical HiDPI capture.
pub fn checked_ratio(ratio: Option<f64>) -> Result<Option<f64>, Failure> {
    match ratio {
        Some(r) if !(r.is_finite() && (0.25..=8.0).contains(&r)) => Err(Failure::invalid("--pixel-ratio must be between 0.25 and 8")),
        r => Ok(r),
    }
}

/// Adds the page `load` made of `target` (an image file, or a web page that
/// brings its own context, pixel ratio and title). Load first: a web page
/// takes seconds, too long to hold the project.
pub fn add(project: &Path, review: &mut Review, target: &str, loaded: Loaded, args: AddArgs) -> Outcome {
    let pixel_ratio = checked_ratio(args.pixel_ratio)?;
    let (choice, option) = match (&args.choice, &args.option) {
        // A replaced page keeps its choice: --option alone renames its option.
        (None, Some(_)) if args.replace => (None, checked_name("--option", args.option)?),
        _ => checked_choice(args.choice, args.option)?,
    };
    let context = args
        .context
        .map(|c| serde_json::from_str::<Value>(&c))
        .transpose()
        .map_err(|e| Failure::invalid(format!("--context is not valid JSON: {e}")))?;
    let taken: Vec<String> = review.pages.iter().map(|p| p.id.clone()).collect();
    let id = match args.id {
        Some(id) => checked_id(&id)?,
        None if args.replace => return Err(Failure::invalid("--replace needs --id")),
        None if crate::web::is_url(target) => id_from_url(target, &taken),
        None => id_from_path(Path::new(target), &taken),
    };
    let (image, animation) = (loaded.image, loaded.animation);
    let context = context.or(loaded.context);
    let pixel_ratio = pixel_ratio.or(loaded.pixel_ratio);
    let existing = review.pages.iter().position(|p| p.id == id);
    // Replacing a page the person took out puts it back: the agent sent it on purpose.
    let mut restored = false;
    let index = match (existing, args.replace) {
        (Some(_), false) => return Err(Failure::invalid(format!("page {id:?} exists: pass --replace to swap its screenshot"))),
        (None, true) => return Err(Failure::not_found(format!("no page {id:?} to replace")).with("pages", taken)),
        (Some(i), true) => {
            let old = &review.pages[i];
            restored = old.removed;
            let mut page = new_page(image, id.clone(), args.title.unwrap_or_else(|| old.title.clone()), animation);
            page.context = context.or_else(|| old.context.clone());
            page.pixel_ratio = pixel_ratio.unwrap_or(old.pixel_ratio);
            page.previous = previous_of(old, args.last_review.as_deref());
            // Still an option, but a new one: the person picks again.
            page.choice = choice.or_else(|| old.choice.clone());
            page.option = option.or_else(|| old.option.clone()).filter(|_| page.choice.is_some());
            // What the person hid stays hidden in the new screenshot.
            for area in old.hidden.clone() {
                page.hide(area);
            }
            review.pages[i] = page;
            i
        }
        (None, false) => {
            if review.pages.len() >= MAX_PAGES {
                return Err(Failure::invalid(format!("at most {MAX_PAGES} pages")));
            }
            let title = args.title.or(loaded.title).unwrap_or_else(|| id.clone());
            let mut page = new_page(image, id.clone(), title, animation);
            page.context = context;
            page.pixel_ratio = pixel_ratio.unwrap_or(1.0);
            page.choice = choice;
            page.option = option;
            let at = match &args.after {
                Some(after) => page_index(review, Some(after))? + 1,
                None => review.pages.len(),
            };
            review.pages.insert(at, page);
            at
        }
    };
    let summary = page_summary(&absolute(project)?, &review.pages[index]);
    let mut out = json!({ "page": summary, "position": index + 1, "replaced": args.replace });
    if restored {
        out["restored"] = json!(true);
    }
    if let Some(capture) = loaded.capture {
        out["capture"] = capture;
    }
    Ok(out)
}

/// The pages of `review` that came from a URL, with how to take each again;
/// `ids` picks some (each must have come from a URL), else all of them but the
/// ones the person took out of the review.
pub fn web_pages(review: &Review, ids: &[String], base: &crate::web::Page) -> Result<Vec<(String, crate::web::Page)>, Failure> {
    let again = |p: &Page| crate::web::again(base, p.context.as_ref(), p.pixel_ratio);
    if ids.is_empty() {
        let pages: Vec<_> = review.pages.iter().filter(|p| !p.removed).filter_map(|p| Some((p.id.clone(), again(p)?))).collect();
        if pages.is_empty() {
            return Err(Failure::invalid("no page of this project came from a URL: recapture those with `add --replace`"));
        }
        return Ok(pages);
    }
    ids.iter()
        .map(|id| {
            let page = &review.pages[page_index(review, Some(id))?];
            let web = again(page)
                .ok_or_else(|| Failure::invalid(format!("page {id:?} did not come from a URL: recapture it with `add --replace`")))?;
            Ok((id.clone(), web))
        })
        .collect()
}

/// Takes a page out of the review (`removed`), or puts it back: what the
/// review window does. The page stays in the project either way.
pub fn set_removed(review: &mut Review, id: &str, removed: bool) -> Outcome {
    let index = page_index(review, Some(id))?;
    if removed && review.pages.iter().enumerate().all(|(i, p)| i == index || p.removed) {
        return Err(Failure::invalid("a review keeps at least one page: cancel the review instead"));
    }
    review.pages[index].removed = removed;
    if removed {
        review.pages[index].chosen = false;
    }
    Ok(json!({ "page": id, "removed": removed }))
}

/// Puts a page before another, or last: the person ordering the review in the window.
pub fn move_page(review: &mut Review, id: &str, before: Option<&str>) -> Outcome {
    let from = page_index(review, Some(id))?;
    if before == Some(id) {
        return Ok(json!({ "page": id, "position": from + 1 }));
    }
    if let Some(b) = before {
        page_index(review, Some(b))?;
    }
    let page = review.pages.remove(from);
    let to = match before {
        Some(b) => review.pages.iter().position(|p| p.id == b).expect("checked above"),
        None => review.pages.len(),
    };
    review.pages.insert(to, page);
    Ok(json!({ "page": id, "position": to + 1 }))
}

/// Pixelates an area of a page for good, to keep private data out of the review.
pub fn hide(review: &mut Review, id: &str, area: Rect) -> Outcome {
    let index = page_index(review, Some(id))?;
    let hidden = review.pages[index].hide(area).ok_or_else(|| Failure::invalid("the area is not on the page"))?;
    Ok(json!({ "page": id, "hidden": hidden }))
}

/// The longest page title kept.
pub const MAX_TITLE_CHARS: usize = 200;

/// Gives a page another title. Its id, which the agent uses, stays.
pub fn rename_page(review: &mut Review, id: &str, title: &str) -> Outcome {
    let index = page_index(review, Some(id))?;
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    if title.is_empty() {
        return Err(Failure::invalid("a page needs a title"));
    }
    if title.chars().count() > MAX_TITLE_CHARS {
        return Err(Failure::invalid(format!("a title has at most {MAX_TITLE_CHARS} characters")));
    }
    review.pages[index].title = title.clone();
    Ok(json!({ "page": id, "title": title }))
}

/// Picks the page's option of its choice (every page of that option; the other
/// options are unpicked), or unpicks it: what the review window does.
pub fn set_chosen(review: &mut Review, id: &str, chosen: bool) -> Outcome {
    let index = page_index(review, Some(id))?;
    let Some(choice) = review.pages[index].choice.clone() else {
        return Err(Failure::invalid(format!("page {id:?} is not an option of a choice")));
    };
    if review.pages[index].removed {
        return Err(Failure::invalid(format!("page {id:?} is out of the review: restore it first")));
    }
    let option = review.pages[index].option_key().to_owned();
    for page in review.pages.iter_mut() {
        if page.choice.as_deref() == Some(choice.as_str()) {
            page.chosen = chosen && !page.removed && page.option_key() == option;
        }
    }
    Ok(json!({ "page": id, "choice": choice, "option": option, "chosen": chosen }))
}

pub fn remove(review: &mut Review, id: &str) -> Outcome {
    let index = page_index(review, Some(id))?;
    if review.pages.len() == 1 {
        return Err(Failure::invalid("a project keeps at least one page"));
    }
    review.pages.remove(index);
    Ok(json!({ "removed": id, "pages": review.pages.len() }))
}

fn session_json(s: &Session) -> Value {
    serde_json::to_value(s).expect("sessions serialize")
}

pub fn status(project: &Path) -> Outcome {
    let review = load_project(project)?;
    let session = read_session(project)?;
    let root = absolute(project)?;
    Ok(json!({
        "project": root,
        "title": review.title,
        "reviewNotes": review.notes.len(),
        "pages": review.pages.iter().map(|p| page_summary(&root, p)).collect::<Vec<_>>(),
        "session": session.as_ref().map(|s| {
            let mut v = session_json(s);
            if s.status == SessionStatus::Open {
                v["waited"] = waited_on(project, s).into();
                v["waiter"] = read_waiter(project).filter(|w| w.session == s.id).map(|w| w.pid).into();
            }
            v
        }),
    }))
}

pub fn detect(path: &Path) -> Outcome {
    let image = load_image(path)?;
    let regions = detect_blocks(&image::DynamicImage::ImageRgba8(image.clone()));
    let regions: Vec<Value> = regions
        .iter()
        .map(|c| {
            let b = c.bounds;
            json!({ "rect": { "x": b.x, "y": b.y, "w": b.w, "h": b.h }, "label": c.target.label, "method": c.target.method })
        })
        .collect();
    Ok(json!({ "size": { "w": image.width(), "h": image.height() }, "regions": regions }))
}

/// Summary of a submitted bundle: where it is and how much it holds.
fn submitted(session: &Session) -> Outcome {
    let feedback = session.output.join("feedback.json");
    let text = std::fs::read_to_string(&feedback).map_err(|e| Failure::io(format!("{}: {e}", feedback.display())))?;
    let json: Value = serde_json::from_str(&text).map_err(|e| Failure::io(e.to_string()))?;
    fn count(items: &Value) -> usize {
        items.as_array().map_or(0, |a| a.iter().map(|i| 1 + count(&i["items"])).sum())
    }
    let pages = json["pages"].as_array().cloned().unwrap_or_default();
    let per_page: Vec<Value> =
        pages.iter().map(|p| json!({ "id": p["id"], "items": count(&p["items"]), "moved": p["images"].get("result").is_some() })).collect();
    let mut out = json!({
        "status": "submitted",
        "session": session.id,
        "feedback": feedback,
        "output": session.output,
        "pagesWithFeedback": per_page.len(),
        "items": per_page.iter().map(|p| p["items"].as_u64().unwrap_or(0)).sum::<u64>(),
        "reviewNotes": json["notes"].as_array().map_or(0, Vec::len),
        "pages": per_page,
        "unchangedPages": json["unchangedPages"].as_array().map_or(0, Vec::len),
    });
    if let Some(choices) = json["choices"].as_array() {
        // What was picked, so the agent knows without opening the file.
        out["choices"] = choices.iter().map(|c| json!({ "choice": c["choice"], "chosen": c["chosen"]["id"] })).collect();
    }
    if let Some(removed) = json["removedPages"].as_array() {
        // The ids, so the agent leaves them out of the next round without opening the file.
        out["removedPages"] = removed.iter().map(|p| p["id"].clone()).collect();
    }
    Ok(out)
}

fn wait_for(project: &Path, session_id: &str, timeout: u64) -> Outcome {
    let deadline = Instant::now() + Duration::from_secs(timeout);
    let mut last_beat: Option<Instant> = None;
    loop {
        // Tell the UI (and any later `review`) that someone is still waiting.
        if last_beat.is_none_or(|t| t.elapsed() >= Duration::from_secs(2)) {
            let _ = heartbeat(project, session_id);
            last_beat = Some(Instant::now());
        }
        let session = read_session(project)?.ok_or_else(|| Failure::new("no_open_session", 4, "the session disappeared"))?;
        if session.id != session_id {
            return Err(Failure::new("busy", 4, "another session replaced this one"));
        }
        match session.status {
            SessionStatus::Submitted => return submitted(&session),
            SessionStatus::Cancelled => return Err(Failure::new("cancelled", 6, "the person cancelled the review: there is no feedback")),
            SessionStatus::Expired => return Err(Failure::new("timeout", 7, "the session expired: there is no feedback")),
            SessionStatus::Open => {}
        }
        if Instant::now() >= deadline {
            // Tell the UI nobody is waiting any more; a late submit is refused.
            let _ = expire_session(project);
            return Err(Failure::new("timeout", 7, format!("no feedback within {timeout} seconds: the session expired")));
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Opens the review window on `project`, unless one already shows it: that
/// one follows the project and comes forward for the new round. True when
/// a window was started.
fn launch(ui: &Path, project: &Path) -> Result<bool, Failure> {
    if editstudio_core::session::viewer_present(project) {
        return Ok(false);
    }
    std::process::Command::new(ui)
        .arg(project)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| true)
        .map_err(|e| Failure::new("ui_unavailable", 3, format!("cannot start {}: {e}", ui.display())))
}

fn no_ui() -> Failure {
    Failure::new(
        "ui_unavailable",
        3,
        "the editStudio app is not installed beside this command (see the README's Install section): pass --ui <exe>, or use --no-launch",
    )
}

const APP: &str = if cfg!(windows) { "editstudio-app.exe" } else { "editstudio-app" };

/// The review UI to launch and where it came from: `--ui`/`EDITSTUDIO_UI`,
/// else the editStudio app installed beside this command, else on PATH.
pub fn resolve_ui(given: Option<PathBuf>) -> Option<(PathBuf, &'static str)> {
    if let Some(ui) = given {
        return Some((ui, "configured"));
    }
    let beside = std::env::current_exe().ok().and_then(|exe| exe.parent().map(|d| d.join(APP)));
    if let Some(app) = beside.filter(|a| a.is_file()) {
        return Some((app, "installed"));
    }
    let app = PathBuf::from("editstudio-app");
    which(&app).then_some((app, "path"))
}

pub fn review(project: &Path, output: &Path, timeout: u64, ui: Option<PathBuf>, no_launch: bool) -> Outcome {
    let ui = if no_launch { None } else { Some(resolve_ui(ui).ok_or_else(no_ui)?.0) };
    let session = start_session(project, output)?;
    if let Some(ui) = ui {
        let project = absolute(project)?;
        if let Err(e) = launch(&ui, &project) {
            let _ = expire_session(&project);
            return Err(e);
        }
    }
    wait_for(project, &session.id, timeout)
}

pub fn wait(project: &Path, timeout: u64) -> Outcome {
    match read_session(project)? {
        Some(s) if s.status == SessionStatus::Submitted => submitted(&s),
        Some(s) => wait_for(project, &s.id, timeout),
        None => Err(Failure::new("no_open_session", 4, "no review session on this project: start one with `editstudio review`")),
    }
}

pub fn open(project: &Path, ui: Option<PathBuf>) -> Outcome {
    load_project(project)?;
    let ui = resolve_ui(ui).ok_or_else(no_ui)?.0;
    let project = absolute(project)?;
    let started = launch(&ui, &project)?;
    Ok(json!({ "project": project, "ui": ui, "alreadyOpen": !started }))
}

/// Runs `f` with the system's OCR as a text reader for feedback, when there is one.
pub fn with_text_reader<T>(f: impl FnOnce(Option<editstudio_core::feedback::ReadText>) -> T) -> T {
    let reader = editstudio_ocr::Reader::new();
    let read = reader.as_ref().map(|r| move |image: &image::RgbaImage| r.read(image));
    f(read.as_ref().map(|r| r as editstudio_core::feedback::ReadText))
}

pub fn export(project: &Path, output: &Path) -> Outcome {
    must_not_exist(output)?;
    let review = load_project(project)?;
    let bundle = with_text_reader(|read| export_review_with(&review, read)).map_err(not_exportable)?;
    bundle.write_to(output).map_err(|e| Failure::io(e.to_string()))?;
    let output = absolute(output)?;
    Ok(json!({ "feedback": output.join("feedback.json"), "output": output, "files": bundle.files.len() + 1 }))
}

pub fn submit(project: &Path) -> Outcome {
    let session = with_text_reader(|read| submit_session(project, read))?;
    submitted(&session)
}

pub fn cancel(project: &Path) -> Outcome {
    let session = cancel_session(project)?;
    Ok(json!({ "status": "cancelled", "session": session.id }))
}

pub fn doctor(ui: Option<PathBuf>) -> Outcome {
    let skills: Vec<(&str, PathBuf, &str)> = crate::setup::skill_dirs()
        .into_iter()
        .map(|(agent, d)| {
            let state = crate::setup::skill_state(&d);
            (agent, d, state)
        })
        .collect();
    let (skill_dir, skill_state) = skills.first().map_or((None, "absent"), |(_, d, s)| (Some(d.clone()), *s));
    let monitors = xcap::Monitor::all().map(|m| m.len()).ok();
    let ui = resolve_ui(ui);
    let ui_ok = ui.as_ref().is_some_and(|(u, _)| u.is_file() || which(u));
    let smart = editstudio_core::smart_model::model_present();
    let mut problems = Vec::new();
    if ui.is_none() {
        problems
            .push("the editStudio app is not installed beside this command (see the README's Install section): `review` needs --no-launch");
    } else if !ui_ok {
        problems.push("the configured review UI was not found");
    }
    let mut skill_problems = Vec::new();
    for (agent, _, state) in &skills {
        match *state {
            "absent" => skill_problems.push(format!("the editstudio skill is not installed for {agent}: run `editstudio setup`")),
            "outdated" => skill_problems.push(format!("the editstudio skill for {agent} is from another version: run `editstudio setup`")),
            _ => {}
        }
    }
    let update = crate::update::status();
    if update["outdated"].as_bool() == Some(true) {
        skill_problems.push(format!(
            "editStudio {} is out (this is {}): run `{}`",
            update["latest"].as_str().unwrap_or_default(),
            env!("CARGO_PKG_VERSION"),
            update["updateWith"].as_str().unwrap_or_default()
        ));
    }
    let codex = crate::setup::codex_state();
    if codex == "hidden" {
        skill_problems.push(crate::setup::CODEX_HIDDEN.to_owned());
    }
    if monitors.is_none() {
        problems.push("screen capture is unavailable in this environment");
    }
    Ok(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "executable": std::env::current_exe().ok(),
        "ui": { "path": ui.as_ref().map(|u| &u.0), "source": ui.as_ref().map(|u| u.1), "found": ui_ok },
        "smartSelect": { "modelDownloaded": smart, "note": if smart { "ready" } else { "the app downloads the model (~45 MB) the first time it opens" } },
        "skill": { "path": skill_dir.map(|d| d.join("SKILL.md")), "installed": skill_state != "absent", "state": skill_state },
        // How this copy was installed, the latest release and how to update.
        "update": update,
        "codexSkillDescriptions": codex,
        "skills": skills.iter().map(|(agent, d, state)| json!({ "agent": agent, "path": d.join("SKILL.md"), "state": state })).collect::<Vec<_>>(),
        // The editstudio MCP server in the other installed agents (`editstudio setup` adds it).
        "mcp": std::env::current_exe().map(|exe| crate::mcp_clients::status(&exe)).unwrap_or_default(),
        "capture": { "available": monitors.is_some(), "monitors": monitors },
        // What `capture --url` loads pages in; null: pass --browser.
        "browser": crate::web::installed_browser(),
        "problems": problems.iter().map(|p| p.to_string()).chain(skill_problems).collect::<Vec<_>>(),
    }))
}

/// Whether a bare program name resolves on PATH.
fn which(program: &Path) -> bool {
    if program.components().count() > 1 {
        return false;
    }
    let exts: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT").unwrap_or(".EXE;.CMD;.BAT".into()).split(';').map(str::to_owned).collect()
    } else {
        vec![String::new()]
    };
    std::env::var_os("PATH").is_some_and(|paths| {
        std::env::split_paths(&paths).any(|dir| {
            exts.iter().any(|ext| {
                let mut name = program.as_os_str().to_owned();
                name.push(ext);
                dir.join(name).is_file()
            })
        })
    })
}

#[cfg(test)]
mod url_ids {
    use super::*;

    #[test]
    fn web_pages_are_named_after_their_route() {
        let none: Vec<String> = Vec::new();
        assert_eq!(id_from_url("http://localhost:3000/", &none), "home");
        assert_eq!(id_from_url("https://site.dev", &none), "home");
        assert_eq!(id_from_url("http://localhost:3000/settings/profile?tab=2#top", &none), "settings-profile");
        assert_eq!(id_from_url("http://localhost:8765/docs/intro.html", &none), "docs-intro");
        assert_eq!(id_from_url("file:///C:/site/about.html", &none), "about");
        assert_eq!(id_from_url("http://x/", &["home".to_owned()]), "home-2");
    }
}
