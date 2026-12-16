//! Lossless project storage, to close a review and continue it later.
//!
//! A project is a folder:
//! ```text
//! project.json
//! pages/<page-id>.png
//! ```
//! Image paths are derived from page ids, never read from the JSON.

use crate::detect::Candidate;
use crate::geometry::{Rect, Size};
use crate::layout::{export_layout, import_layout, LayoutError};
use crate::note::{Note, Shape, MAX_NOTES};
use crate::page::Page;
use crate::review::{valid_page_id, Review, MAX_COMMENT_CHARS, MAX_PAGES};
use crate::MAX_PIXELS;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::fmt;
use std::path::Path;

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
    Layout { page_id: String, error: LayoutError },
    Invalid(String),
}

impl fmt::Display for ProjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProjectError::Io(e) => write!(f, "project file error: {e}"),
            ProjectError::Json(e) => write!(f, "invalid project JSON: {e}"),
            ProjectError::Image(e) => write!(f, "invalid page image: {e}"),
            ProjectError::Layout { page_id, error } => write!(f, "invalid layout on page {page_id}: {error}"),
            ProjectError::Invalid(e) => write!(f, "invalid project: {e}"),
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    context: Option<Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    candidates: Vec<Candidate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    layout: Option<Value>,
    notes: Vec<Note>,
}

fn image_path(id: &str) -> String {
    format!("pages/{id}.png")
}

fn png(image: &image::RgbaImage) -> Result<Vec<u8>, ProjectError> {
    let mut bytes = Vec::new();
    image
        .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
        .map_err(|e| ProjectError::Image(e.to_string()))?;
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
        let inside = match note.shape {
            Shape::Global => true,
            Shape::Point { at } => canvas.contains(at),
            Shape::Rect { rect } => !rect.is_empty() && rect.intersect(&canvas) == rect,
        };
        if !inside {
            return invalid(format!("note {} lies outside its page", note.id));
        }
    }
    if let Some(layout) = &page.layout {
        crate::layout::validate_layout(layout, size)
            .map_err(|error| ProjectError::Layout { page_id: page.id.clone(), error })?;
    }
    Ok(())
}

/// Saves the review into `dir` (created if needed). Images are written first,
/// `project.json` last via a rename; images of removed pages are then deleted.
pub fn save_project(review: &Review, dir: &Path) -> Result<(), ProjectError> {
    check_review(review)?;
    let mut pages = Vec::with_capacity(review.pages.len());
    for page in &review.pages {
        let layout = match &page.layout {
            Some(l) => Some(
                export_layout(l).map_err(|error| ProjectError::Layout { page_id: page.id.clone(), error })?,
            ),
            None => None,
        };
        pages.push(PageFile {
            id: page.id.clone(),
            title: page.title.clone(),
            created_at: page.created_at.clone(),
            context: page.context.clone(),
            candidates: page.candidates.clone(),
            layout,
            notes: page.notes.clone(),
        });
    }
    let file = ProjectFile {
        format: FORMAT.into(),
        version: VERSION,
        title: review.title.clone(),
        notes: review.notes.clone(),
        pages,
    };
    let text = serde_json::to_string_pretty(&file)?;
    std::fs::create_dir_all(dir.join("pages"))?;
    for page in &review.pages {
        std::fs::write(dir.join(image_path(&page.id)), png(&page.image)?)?;
    }
    let tmp = dir.join(format!("{PROJECT_FILE}.tmp"));
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, dir.join(PROJECT_FILE))?;
    // Remove images of pages no longer in the project.
    let keep: HashSet<String> = review.pages.iter().map(|p| format!("{}.png", p.id)).collect();
    for entry in std::fs::read_dir(dir.join("pages"))? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".png") && !keep.contains(&name) && entry.file_type()?.is_file() {
            std::fs::remove_file(entry.path())?;
        }
    }
    Ok(())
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
    let mut review = Review { title: file.title, notes: file.notes, pages: Vec::with_capacity(file.pages.len()) };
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
            Some(v) => {
                Some(import_layout(v, size).map_err(|error| ProjectError::Layout { page_id: p.id.clone(), error })?)
            }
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
            created_at: p.created_at,
        });
    }
    check_review(&review)?;
    Ok(review)
}
