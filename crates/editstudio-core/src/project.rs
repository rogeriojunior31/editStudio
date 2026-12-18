//! Lossless project storage, to close a review and continue it later.
//!
//! A project is a folder:
//! ```text
//! project.json
//! pages/<page-id>.png
//! pages/<page-id>.previous.png   the screenshot it replaced, when there is one
//! ```
//! Image paths are derived from page ids, never read from the JSON.

use crate::detect::Candidate;
use crate::fsutil::{write_atomic, ProjectLock};
use crate::geometry::{Rect, Size};
use crate::layout::{export_layout, import_layout, LayoutError};
use crate::note::{Note, Shape, MAX_NOTES};
use crate::page::{Page, PreviousPage};
use crate::review::{valid_page_id, Review, MAX_COMMENT_CHARS, MAX_PAGES};
use crate::MAX_PIXELS;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

pub const FORMAT: &str = "editstudio-project";
pub const VERSION: u32 = 1;
pub const PROJECT_FILE: &str = "project.json";
const MAX_IMAGE_SIDE: u32 = 32_767;
const MAX_IMAGE_FILE_BYTES: u64 = 48 * 1024 * 1024;
const MAX_PROJECT_FILE_BYTES: u64 = 96 * 1024 * 1024;
const MAX_CANDIDATES: usize = 4096;

#[derive(Debug)]
pub enum ProjectError {
    Io(std::io::Error),
    Json(serde_json::Error),
    Image(String),
    Layout {
        page_id: String,
        error: LayoutError,
    },
    Invalid(String),
    /// Someone else saved the project since it was loaded: reload, reapply, save.
    Conflict {
        expected: u64,
        found: u64,
    },
}

impl fmt::Display for ProjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProjectError::Io(e) => write!(f, "project file error: {e}"),
            ProjectError::Json(e) => write!(f, "invalid project JSON: {e}"),
            ProjectError::Image(e) => write!(f, "invalid page image: {e}"),
            ProjectError::Layout { page_id, error } => write!(f, "invalid layout on page {page_id}: {error}"),
            ProjectError::Invalid(e) => write!(f, "invalid project: {e}"),
            ProjectError::Conflict { expected, found } => write!(
                f,
                "the project changed since it was loaded (revision {found}, expected {expected}): reload it and apply the change again"
            ),
        }
    }
}

impl std::error::Error for ProjectError {}

impl From<std::io::Error> for ProjectError {
    fn from(e: std::io::Error) -> Self {
        ProjectError::Io(e)
    }
}

impl From<serde_json::Error> for ProjectError {
    fn from(e: serde_json::Error) -> Self {
        ProjectError::Json(e)
    }
}

fn invalid<T>(message: impl Into<String>) -> Result<T, ProjectError> {
    Err(ProjectError::Invalid(message.into()))
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ProjectFile {
    format: String,
    version: u32,
    /// Bumped on every save; a save based on an older revision is refused.
    #[serde(default)]
    revision: u64,
    title: String,
    notes: Vec<String>,
    pages: Vec<PageFile>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PageFile {
    id: String,
    title: String,
    created_at: String,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pixel_ratio: f64,
    /// Fingerprint of the page image, so unchanged images are not rewritten.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    image_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    context: Option<Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    candidates: Vec<Candidate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    layout: Option<Value>,
    notes: Vec<Note>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    previous: Option<PreviousFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    animation: Option<crate::animation::Animation>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    removed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    choice: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    option: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    chosen: bool,
    /// Areas pixelated to keep private data out; the image is pixelated there.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    hidden: Vec<Rect>,
}

/// The replaced screenshot's record; its image is `pages/<id>.previous.png`.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PreviousFile {
    created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    image_hash: Option<String>,
    notes: Vec<Note>,
}

fn one() -> f64 {
    1.0
}

fn is_one(v: &f64) -> bool {
    *v == 1.0
}

/// What a save needs from the project as it is on disk.
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct DiskState {
    #[serde(default)]
    revision: u64,
    #[serde(default)]
    pages: Vec<DiskPage>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DiskPage {
    id: String,
    #[serde(default)]
    image_hash: Option<String>,
    #[serde(default)]
    previous: Option<DiskPrevious>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DiskPrevious {
    #[serde(default)]
    image_hash: Option<String>,
}

fn disk_state(dir: &Path) -> Result<DiskState, ProjectError> {
    match std::fs::read(dir.join(PROJECT_FILE)) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(DiskState::default()),
        Err(e) => Err(e.into()),
    }
}

fn image_hash(image: &image::RgbaImage) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (image.width(), image.height()).hash(&mut h);
    image.as_raw().hash(&mut h);
    format!("{:016x}", h.finish())
}

fn image_path(id: &str) -> String {
    format!("pages/{id}.png")
}

/// Where a saved project keeps a page's current screenshot.
pub fn page_image(project: &Path, id: &str) -> PathBuf {
    project.join("pages").join(format!("{id}.png"))
}

fn previous_path(id: &str) -> String {
    format!("pages/{id}.previous.png")
}

fn png(image: &image::RgbaImage) -> Result<Vec<u8>, ProjectError> {
    let mut bytes = Vec::new();
    image.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).map_err(|e| ProjectError::Image(e.to_string()))?;
    Ok(bytes)
}

fn check_review(review: &Review) -> Result<(), ProjectError> {
    if review.pages.len() > MAX_PAGES {
        return invalid(format!("at most {MAX_PAGES} pages"));
    }
    if review.notes.iter().any(|n| n.chars().count() > MAX_COMMENT_CHARS) {
        return invalid("review note too long");
    }
    let mut ids = HashSet::new();
    for page in &review.pages {
        if !valid_page_id(&page.id) || !ids.insert(page.id.as_str()) {
            return invalid(format!("invalid or duplicate page id {:?}", page.id));
        }
        check_page(page)?;
    }
    Ok(())
}

fn check_page(page: &Page) -> Result<(), ProjectError> {
    let size = page.size();
    if size.w <= 0 || size.h <= 0 || size.w as i64 * size.h as i64 > MAX_PIXELS {
        return invalid(format!("page {} has an invalid image size", page.id));
    }
    if page.notes.len() > MAX_NOTES || page.candidates.len() > MAX_CANDIDATES {
        return invalid(format!("page {} has too many notes or regions", page.id));
    }
    let canvas = Rect::new(0, 0, size.w, size.h);
    let mut note_ids = HashSet::new();
    for note in &page.notes {
        if note.id.is_empty() || !note_ids.insert(note.id.as_str()) {
            return invalid(format!("page {} has a missing or duplicate note id", page.id));
        }
        if note.comment.chars().count() > MAX_COMMENT_CHARS {
            return invalid(format!("note {} is too long", note.id));
        }
        let inside = match &note.shape {
            Shape::Global => true,
            Shape::Point { at } => canvas.contains(*at),
            Shape::Rect { rect } => !rect.is_empty() && rect.intersect(&canvas) == *rect,
            Shape::Arrow { from, to } => canvas.contains(*from) && canvas.contains(*to) && from != to,
            Shape::Stroke { points, pen } => {
                if pen.as_ref().is_some_and(|p| crate::Pen::new(&p.color, p.size).is_none()) {
                    return invalid(format!("note {} has a pen color that is not #rrggbb", note.id));
                }
                (2..=crate::MAX_STROKE_POINTS).contains(&points.len()) && points.iter().all(|p| canvas.contains(*p))
            }
        };
        if !inside {
            return invalid(format!("note {} lies outside its page", note.id));
        }
    }
    if let Some(animation) = &page.animation {
        animation.validate(canvas).map_err(|e| ProjectError::Invalid(format!("page {}: {e}", page.id)))?;
    }
    if let Some(layout) = &page.layout {
        crate::layout::validate_layout(layout, size).map_err(|error| ProjectError::Layout { page_id: page.id.clone(), error })?;
    }
    Ok(())
}

/// Saves the review into `dir` (created if needed) and returns the new
/// revision; store it in `review.revision` to save again later.
///
/// Refused with [`ProjectError::Conflict`] when the project on disk is not at
/// `review.revision` (someone else saved in between). Changed images are
/// written first, `project.json` last, both atomically; images of removed
/// pages are then deleted.
pub fn save_project(review: &Review, dir: &Path) -> Result<u64, ProjectError> {
    let _lock = ProjectLock::acquire(dir)?;
    save_locked(review, dir)
}

/// Loads, changes and saves the project as one step no other process can
/// interleave with. When `change` fails nothing is saved.
pub fn update_project<T, E: From<ProjectError>>(dir: &Path, change: impl FnOnce(&mut Review) -> Result<T, E>) -> Result<T, E> {
    let _lock = ProjectLock::acquire(dir).map_err(ProjectError::from)?;
    let mut review = load_project(dir)?;
    let out = change(&mut review)?;
    save_locked(&review, dir)?;
    Ok(out)
}

/// [`save_project`] for callers already holding the project lock.
pub(crate) fn save_locked(review: &Review, dir: &Path) -> Result<u64, ProjectError> {
    check_review(review)?;
    let disk = disk_state(dir)?;
    if disk.revision != review.revision {
        return Err(ProjectError::Conflict { expected: review.revision, found: disk.revision });
    }
    let saved_previous: HashMap<String, Option<String>> =
        disk.pages.iter().map(|p| (p.id.clone(), p.previous.as_ref().and_then(|v| v.image_hash.clone()))).collect();
    let saved: HashMap<String, Option<String>> = disk.pages.into_iter().map(|p| (p.id, p.image_hash)).collect();
    let mut pages = Vec::with_capacity(review.pages.len());
    let mut changed = Vec::new();
    let mut changed_previous = Vec::new();
    for page in &review.pages {
        let layout = match &page.layout {
            Some(l) => Some(export_layout(l).map_err(|error| ProjectError::Layout { page_id: page.id.clone(), error })?),
            None => None,
        };
        let hash = image_hash(&page.image);
        if saved.get(&page.id) != Some(&Some(hash.clone())) || !dir.join(image_path(&page.id)).is_file() {
            changed.push(page);
        }
        pages.push(PageFile {
            id: page.id.clone(),
            title: page.title.clone(),
            created_at: page.created_at.clone(),
            pixel_ratio: page.pixel_ratio,
            image_hash: Some(hash),
            context: page.context.clone(),
            candidates: page.candidates.clone(),
            layout,
            notes: page.notes.clone(),
            previous: page.previous.as_ref().map(|prev| {
                let hash = image_hash(&prev.image);
                if saved_previous.get(&page.id) != Some(&Some(hash.clone())) || !dir.join(previous_path(&page.id)).is_file() {
                    changed_previous.push((page.id.as_str(), &prev.image));
                }
                PreviousFile { created_at: prev.created_at.clone(), image_hash: Some(hash), notes: prev.notes.clone() }
            }),
            animation: page.animation.clone(),
            removed: page.removed,
            choice: page.choice.clone(),
            option: page.option.clone(),
            chosen: page.chosen,
            hidden: page.hidden.clone(),
        });
    }
    let revision = review.revision + 1;
    let file =
        ProjectFile { format: FORMAT.into(), version: VERSION, revision, title: review.title.clone(), notes: review.notes.clone(), pages };
    let text = serde_json::to_string_pretty(&file)?;
    std::fs::create_dir_all(dir.join("pages"))?;
    for page in changed {
        write_atomic(&dir.join(image_path(&page.id)), &png(&page.image)?)?;
    }
    for (id, image) in changed_previous {
        write_atomic(&dir.join(previous_path(id)), &png(image)?)?;
    }
    write_atomic(&dir.join(PROJECT_FILE), text.as_bytes())?;
    // Remove images of pages no longer in the project.
    let mut keep: HashSet<String> = review.pages.iter().map(|p| format!("{}.png", p.id)).collect();
    keep.extend(review.pages.iter().filter(|p| p.previous.is_some()).map(|p| format!("{}.previous.png", p.id)));
    for entry in std::fs::read_dir(dir.join("pages"))? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".png") && !keep.contains(&name) && entry.file_type()?.is_file() {
            std::fs::remove_file(entry.path())?;
        }
    }
    Ok(revision)
}

fn load_image(path: &Path) -> Result<image::RgbaImage, ProjectError> {
    let len = std::fs::metadata(path)?.len();
    if len > MAX_IMAGE_FILE_BYTES {
        return Err(ProjectError::Image(format!("{} is larger than 48 MiB", path.display())));
    }
    let mut reader = image::ImageReader::open(path)?;
    reader.set_format(image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_SIDE);
    limits.max_image_height = Some(MAX_IMAGE_SIDE);
    limits.max_alloc = Some(MAX_PIXELS as u64 * 4 * 2);
    reader.limits(limits);
    let image = reader.decode().map_err(|e| ProjectError::Image(format!("{}: {e}", path.display())))?;
    if image.width() as i64 * image.height() as i64 > MAX_PIXELS {
        return Err(ProjectError::Image(format!("{} has more than 32 million pixels", path.display())));
    }
    Ok(image.to_rgba8())
}

/// Opens a project folder saved by [`save_project`], validating everything.
pub fn load_project(dir: &Path) -> Result<Review, ProjectError> {
    let path = dir.join(PROJECT_FILE);
    if std::fs::metadata(&path)?.len() > MAX_PROJECT_FILE_BYTES {
        return invalid("project.json is larger than 96 MiB");
    }
    let file: ProjectFile = serde_json::from_slice(&std::fs::read(&path)?)?;
    if file.format != FORMAT {
        return invalid(format!("not an editStudio project (format {:?})", file.format));
    }
    if file.version != VERSION {
        return invalid(format!("unsupported project version {}", file.version));
    }
    let mut review = Review { title: file.title, notes: file.notes, pages: Vec::with_capacity(file.pages.len()), revision: file.revision };
    if file.pages.len() > MAX_PAGES {
        return invalid(format!("at most {MAX_PAGES} pages"));
    }
    for p in file.pages {
        if !valid_page_id(&p.id) {
            return invalid(format!("invalid page id {:?}", p.id));
        }
        let image = load_image(&dir.join(image_path(&p.id)))?;
        let size = Size::new(image.width() as i32, image.height() as i32);
        let layout = match &p.layout {
            Some(v) => Some(import_layout(v, size).map_err(|error| ProjectError::Layout { page_id: p.id.clone(), error })?),
            None => None,
        };
        let previous = match p.previous {
            Some(prev) => Some(Box::new(PreviousPage {
                image: load_image(&dir.join(previous_path(&p.id)))?,
                notes: prev.notes,
                created_at: prev.created_at,
            })),
            None => None,
        };
        review.pages.push(Page {
            id: p.id,
            title: p.title,
            image,
            notes: p.notes,
            layout,
            candidates: p.candidates,
            context: p.context,
            pixel_ratio: p.pixel_ratio,
            created_at: p.created_at,
            previous,
            animation: p.animation,
            removed: p.removed,
            choice: p.choice,
            option: p.option,
            chosen: p.chosen,
            hidden: p.hidden,
        });
    }
    check_review(&review)?;
    Ok(review)
}
