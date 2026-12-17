use editstudio_core::follow::classify_parent;
use editstudio_core::layout::*;
use editstudio_core::project::{update_project, PROJECT_FILE};
use editstudio_core::{
    detect_blocks, export_review, load_project, save_project, Note, Page, Point, ProjectError, Rect, RectF, Review,
    Target,
};
use image::{Rgba, RgbaImage};
use serde_json::Value;
use std::path::PathBuf;

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("editstudio-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn image(seed: u32) -> RgbaImage {
    let mut img = RgbaImage::from_fn(200, 150, |x, y| Rgba([(x * 7 + seed) as u8, (y * 5) as u8, 120, 255]));
    for y in 20..60 {
        for x in 20..120 {
            img.put_pixel(x, y, Rgba([240, 64, 80, 255]));
        }
    }
    img
}

/// A review exercising everything a project must keep: context, detected
/// regions, a moved component with fractional geometry, movement and child
/// notes, a point, a page note and review-level notes.
fn rich_review() -> Review {
    let mut home = Page::new(image(1), "Home");
    home.id = "home".into();
    home.pixel_ratio = 2.0;
    home.context = Some(serde_json::json!({ "url": "http://localhost:3000/", "viewport": [1440, 900] }));
    home.candidates = detect_blocks(&image::DynamicImage::ImageRgba8(home.image.clone()));
    let mut l = create_layout(home.size(), &home.candidates).unwrap();
    let id = add_layout_region(&mut l, RectF::new(20.0, 20.0, 100.0, 40.0), "Banner").unwrap().unwrap();
    transform_layout_group(&mut l, &id, RectF::new(60.25, 80.5, 120.5, 48.25));
    let mut child = Note::rect(Rect::new(70, 90, 20, 10), "Bigger text");
    child.parent = classify_parent(Rect::new(70, 90, 20, 10), Some(&l));
    let mut point = Note::point(Point::new(5, 5), "Logo");
    point.target = Target::vision("color-region", "Color region");
    point.recognized_text = Some(serde_json::json!({ "text": "ACME" }));
    home.notes = vec![
        Note { movement_source: Some(RectF::new(20.0, 20.0, 100.0, 40.0)), ..Note::rect(Rect::new(60, 80, 121, 49), "Move it") },
        child,
        point,
        Note::global("Darker background"),
    ];
    home.layout = Some(l);
    let mut settings = Page::new(image(2), "Settings");
    settings.id = "settings".into();
    Review { title: "Round 1".into(), notes: vec!["Brand blue".into()], pages: vec![home, settings], ..Default::default() }
}

fn assert_same(a: &Review, b: &Review) {
    assert_eq!(a.title, b.title);
    assert_eq!(a.notes, b.notes);
    assert_eq!(a.pages.len(), b.pages.len());
    for (x, y) in a.pages.iter().zip(&b.pages) {
        assert_eq!(x.id, y.id);
        assert_eq!(x.title, y.title);
        assert_eq!(x.pixel_ratio, y.pixel_ratio);
        assert_eq!(x.created_at, y.created_at);
        assert_eq!(x.context, y.context);
        assert_eq!(x.candidates, y.candidates);
        assert_eq!(x.layout, y.layout);
        assert_eq!(x.notes, y.notes);
        assert!(x.image == y.image, "page {} image differs", x.id);
    }
}

#[test]
fn projects_round_trip_losslessly() {
    let dir = TempDir::new("roundtrip");
    let review = rich_review();
    save_project(&review, &dir.0).unwrap();
    assert!(dir.0.join("pages/home.png").is_file());
    assert!(dir.0.join("pages/settings.png").is_file());
    let loaded = load_project(&dir.0).unwrap();
    assert_same(&review, &loaded);
    // Feedback from the reopened project is identical (apart from the export time).
    let strip = |mut v: Value| {
        v.as_object_mut().unwrap().remove("exportedAt");
        v
    };
    let a = export_review(&review).unwrap();
    let b = export_review(&loaded).unwrap();
    assert_eq!(strip(a.json), strip(b.json));
    assert_eq!(a.files, b.files);
    // Saving the reopened project again changes nothing but the revision, and
    // rewrites no image.
    let image = dir.0.join("pages/home.png");
    let written = std::fs::metadata(&image).unwrap().modified().unwrap();
    let before = std::fs::read_to_string(dir.0.join(PROJECT_FILE)).unwrap();
    assert_eq!(loaded.revision, 1);
    assert_eq!(save_project(&loaded, &dir.0).unwrap(), 2);
    let after = std::fs::read_to_string(dir.0.join(PROJECT_FILE)).unwrap();
    assert_eq!(after.replace("\"revision\": 2", "\"revision\": 1"), before);
    assert_eq!(std::fs::metadata(&image).unwrap().modified().unwrap(), written);
}

#[test]
fn saving_from_a_stale_revision_is_refused() {
    let dir = TempDir::new("conflict");
    save_project(&rich_review(), &dir.0).unwrap();
    // Two editors load revision 1; the first save wins.
    let mut ui = load_project(&dir.0).unwrap();
    let mut agent = load_project(&dir.0).unwrap();
    agent.notes.push("from the agent".into());
    assert_eq!(save_project(&agent, &dir.0).unwrap(), 2);
    ui.notes.push("from the UI".into());
    match save_project(&ui, &dir.0) {
        Err(ProjectError::Conflict { expected: 1, found: 2 }) => {}
        other => panic!("expected a conflict, got {other:?}"),
    }
    assert_eq!(load_project(&dir.0).unwrap().notes, vec!["Brand blue", "from the agent"]);
    // update_project applies a change to the latest revision.
    update_project(&dir.0, |r| {
        r.notes.push("from the UI".into());
        Ok::<_, ProjectError>(())
    })
    .unwrap();
    ui = load_project(&dir.0).unwrap();
    assert_eq!((ui.revision, ui.notes.len()), (3, 3));
    // Many processes' worth of concurrent updates: none is lost.
    let threads: Vec<_> = (0..8)
        .map(|i| {
            let dir = dir.0.clone();
            std::thread::spawn(move || {
                update_project(&dir, |r| {
                    r.notes.push(format!("thread {i}"));
                    Ok::<_, ProjectError>(())
                })
                .unwrap()
            })
        })
        .collect();
    threads.into_iter().for_each(|t| t.join().unwrap());
    assert_eq!(load_project(&dir.0).unwrap().notes.len(), 11);
}

#[test]
fn removed_pages_lose_their_images() {
    let dir = TempDir::new("cleanup");
    let mut review = rich_review();
    review.revision = save_project(&review, &dir.0).unwrap();
    review.pages.retain(|p| p.id != "settings");
    save_project(&review, &dir.0).unwrap();
    assert!(!dir.0.join("pages/settings.png").exists());
    assert_eq!(load_project(&dir.0).unwrap().pages.len(), 1);
}

#[test]
fn corrupt_projects_are_rejected() {
    let dir = TempDir::new("corrupt");
    save_project(&rich_review(), &dir.0).unwrap();
    let path = dir.0.join(PROJECT_FILE);
    let valid: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let rejects = |edit: &dyn Fn(&mut Value)| {
        let mut v = valid.clone();
        edit(&mut v);
        std::fs::write(&path, serde_json::to_string(&v).unwrap()).unwrap();
        load_project(&dir.0).is_err()
    };
    assert!(rejects(&|v| v["format"] = "edithere".into()));
    assert!(rejects(&|v| v["version"] = 2.into()));
    assert!(rejects(&|v| v["unexpected"] = true.into()));
    // Ids become file names: path tricks are refused.
    assert!(rejects(&|v| v["pages"][0]["id"] = "../home".into()));
    assert!(rejects(&|v| v["pages"][1]["id"] = "home".into()));
    // A note outside the page.
    assert!(rejects(&|v| v["pages"][0]["notes"][2]["shape"]["at"]["x"] = 5000.into()));
    // A broken layout (piece reusing pixels).
    assert!(rejects(&|v| {
        let source = v["pages"][0]["layout"]["pieces"][0]["source"].clone();
        v["pages"][0]["layout"]["pieces"][1]["source"] = source;
    }));
    // A missing image.
    std::fs::write(&path, serde_json::to_string(&valid).unwrap()).unwrap();
    std::fs::remove_file(dir.0.join("pages/settings.png")).unwrap();
    assert!(matches!(load_project(&dir.0), Err(ProjectError::Io(_))));
}

#[test]
fn invalid_reviews_are_not_saved() {
    let dir = TempDir::new("invalid");
    let mut review = rich_review();
    review.pages[1].id = "home".into();
    assert!(save_project(&review, &dir.0).is_err());
    assert!(!dir.0.join(PROJECT_FILE).exists());
}
