use editstudio_core::feedback::*;
use editstudio_core::follow::classify_parent;
use editstudio_core::layout::*;
use editstudio_core::Review;
use editstudio_core::{Candidate, Note, Page, Point, Rect, RectF, Size, Target};
use image::{Rgba, RgbaImage};
use serde_json::{json, Value};

fn rf(x: f64, y: f64, w: f64, h: f64) -> RectF {
    RectF::new(x, y, w, h)
}

fn image() -> RgbaImage {
    RgbaImage::from_fn(160, 120, |x, y| Rgba([(x * 13 % 256) as u8, (y * 17 % 256) as u8, 90, 255]))
}

fn page(id: &str) -> Page {
    let mut p = Page::new(image(), id.to_uppercase());
    p.id = id.into();
    p
}

fn table() -> Vec<Candidate> {
    [(10, 10, 30, 20, "Cell 1"), (40, 10, 30, 20, "Cell 2"), (10, 10, 60, 40, "Table")]
        .iter()
        .map(|&(x, y, w, h, l)| Candidate::new(Rect::new(x, y, w, h), Target::vision(format!("test-{}", l.len()), l)))
        .collect()
}

fn group(l: &LayoutState, label: &str) -> String {
    l.groups.iter().find(|g| g.label == label).unwrap().id.clone()
}

fn export(review: &Review) -> FeedbackBundle {
    export_review(review).expect("exportable")
}

#[test]
fn notes_export_as_numbered_items_in_page_pixels() {
    let mut home = page("home");
    home.notes = vec![
        Note::global("Too much whitespace overall"),
        Note::point(Point::new(12, 34), "Wrong icon"),
        Note::rect(Rect::new(10, 20, 30, 40), "Make this bold"),
    ];
    home.context = Some(json!({ "url": "http://localhost:3000/" }));
    let review = Review {
        title: "Landing".into(),
        notes: vec!["Use the brand blue everywhere".into()],
        pages: vec![home, page("settings")],
        ..Default::default()
    };
    let bundle = export(&review);
    let j = &bundle.json;
    assert_eq!(j["format"], "editstudio-feedback");
    assert_eq!(j["version"], 1);
    assert_eq!(j["notes"], json!(["Use the brand blue everywhere"]));
    assert_eq!(j["unchangedPages"], json!([{ "id": "settings", "title": "SETTINGS" }]));
    let p = &j["pages"][0];
    assert_eq!(p["id"], "home");
    assert_eq!(p["size"], json!({ "w": 160, "h": 120 }));
    assert_eq!(p["context"]["url"], "http://localhost:3000/");
    assert_eq!(p["images"], json!({ "original": "pages/home/original.png", "annotated": "pages/home/annotated.png" }));
    assert_eq!(
        p["items"],
        json!([
            { "n": 1, "kind": "page", "comment": "Too much whitespace overall" },
            { "n": 2, "kind": "point", "at": { "x": 12, "y": 34 }, "comment": "Wrong icon", "crop": "pages/home/items/2.png" },
            { "n": 3, "kind": "region", "rect": { "x": 10, "y": 20, "w": 30, "h": 40 }, "comment": "Make this bold", "crop": "pages/home/items/3.png" },
        ])
    );
    // Only pages with feedback carry images; no result image without layout changes.
    assert_eq!(
        bundle.files.keys().collect::<Vec<_>>(),
        ["pages/home/annotated.png", "pages/home/items/2.png", "pages/home/items/3.png", "pages/home/original.png"]
    );
}

#[test]
fn moves_carry_from_to_scale_label_and_children_in_original_space() {
    let mut p = page("home");
    let mut l = create_layout(p.size(), &table()).unwrap();
    let t = group(&l, "Table");
    transform_layout_group(&mut l, &t, rf(80.0, 60.0, 60.0, 40.0)); // no scale
    let c2 = group(&l, "Cell 2");
    transform_layout_group(&mut l, &c2, rf(0.0, 90.0, 45.0, 30.0)); // scaled 1.5
    p.layout = Some(l.clone());
    let mut child = Note::rect(Rect::new(85, 65, 20, 10), "Tighten padding");
    child.parent = classify_parent(Rect::new(85, 65, 20, 10), Some(&l));
    let table_note =
        Note { movement_source: Some(rf(10.0, 10.0, 60.0, 40.0)), ..Note::rect(Rect::new(80, 60, 60, 40), "Move the table down-right") };
    p.notes = vec![child, table_note];
    let bundle = export(&Review { title: "t".into(), notes: vec![], pages: vec![p], ..Default::default() });
    let items = &bundle.json["pages"][0]["items"];
    assert_eq!(
        items[0],
        json!({
            "n": 1, "kind": "move", "label": "Table",
            "from": { "x": 10, "y": 10, "w": 60, "h": 40 },
            "to": { "x": 80, "y": 60, "w": 60, "h": 40 },
            "comment": "Move the table down-right",
            "crop": "pages/home/items/1.png",
            "items": [{
                "n": 2, "kind": "region",
                "rect": { "x": 85, "y": 65, "w": 20, "h": 10 },
                "original": { "x": 15, "y": 15, "w": 20, "h": 10 },
                "comment": "Tighten padding",
                "crop": "pages/home/items/2.png"
            }]
        })
    );
    // A move nobody wrote about is still listed, numbered after the notes.
    assert_eq!(
        items[1],
        json!({
            "n": 3, "kind": "move", "label": "Cell 2",
            "from": { "x": 40, "y": 10, "w": 30, "h": 20 },
            "to": { "x": 0, "y": 90, "w": 45, "h": 30 },
            "scale": { "x": 1.5, "y": 1.5 },
            "crop": "pages/home/items/3.png"
        })
    );
    assert_eq!(items.as_array().unwrap().len(), 2);
    assert_eq!(bundle.json["pages"][0]["images"]["result"], "pages/home/result.png");
    assert!(bundle.files.contains_key("pages/home/result.png"));
}

#[test]
fn detected_targets_are_described_but_manual_ones_are_not() {
    let mut p = page("home");
    let mut n = Note::rect(Rect::new(10, 10, 30, 20), "Cell");
    n.target = Target::vision("table-cell", "Table cell");
    p.notes = vec![n, Note::point(Point::new(1, 1), "x")];
    let items =
        export(&Review { title: "t".into(), notes: vec![], pages: vec![p], ..Default::default() }).json["pages"][0]["items"].clone();
    assert_eq!(items[0]["target"], json!({ "label": "Table cell", "method": "table-cell", "source": "vision" }));
    assert!(items[1].get("target").is_none());
}

#[test]
fn export_is_blocked_with_precise_issues() {
    let mut p = page("home");
    let mut l = create_layout(p.size(), &table()).unwrap();
    let t = group(&l, "Table");
    transform_layout_group(&mut l, &t, rf(80.0, 60.0, 60.0, 40.0));
    p.layout = Some(l.clone());
    let blank = Note::point(Point::new(1, 1), "   ");
    let mut unsure = Note::rect(Rect::new(70, 50, 30, 30), "half in, half out");
    unsure.parent = classify_parent(Rect::new(70, 50, 30, 30), Some(&l));
    p.notes = vec![blank.clone(), unsure.clone()];
    let mut bad = page("bad/id");
    bad.notes = vec![Note::global("ok")];
    let err =
        export_review(&Review { title: "t".into(), notes: vec!["  ".into()], pages: vec![p, bad], ..Default::default() }).unwrap_err();
    let reasons: Vec<(&str, Option<&str>)> = err.0.iter().map(|i| (i.reason, i.note_id.as_deref())).collect();
    assert!(reasons.contains(&("empty_review_note", None)));
    assert!(reasons.contains(&("empty_comment", Some(blank.id.as_str()))));
    assert!(reasons.contains(&("unconfirmed_parent", Some(unsure.id.as_str()))));
    assert!(reasons.contains(&("invalid_page_id", None)));
    assert!(export_review(&Review::default()).is_err());
}

#[test]
fn bundle_writes_images_then_json() {
    let mut p = page("home");
    p.notes = vec![Note::global("hello")];
    let bundle = export(&Review { title: "t".into(), notes: vec![], pages: vec![p], ..Default::default() });
    let dir = std::env::temp_dir().join(format!("editstudio-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    bundle.write_to(&dir).unwrap();
    let json: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("feedback.json")).unwrap()).unwrap();
    assert_eq!(json, bundle.json);
    let decoded = image::open(dir.join("pages/home/original.png")).unwrap().to_rgba8();
    assert_eq!(decoded, image());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn page_layout_changes_move_notes_along() {
    let mut p = page("home");
    let l = create_layout(p.size(), &table()).unwrap();
    p.set_layout(l.clone());
    p.notes = vec![Note::point(Point::new(20, 20), "on cell 1")];
    let mut after = l.clone();
    let c1 = group(&after, "Cell 1");
    transform_layout_group(&mut after, &c1, rf(90.0, 70.0, 30.0, 20.0));
    p.set_layout(after);
    assert_eq!(p.notes[0].shape, editstudio_core::Shape::Point { at: Point::new(100, 80) });
    assert!(p.has_feedback());
    let _ = Size::new(0, 0);
}

#[test]
fn move_region_reuses_detected_blocks_and_updates_its_note() {
    let mut p = page("home");
    p.candidates = table();
    p.notes = vec![Note::point(Point::new(20, 20), "on cell 1")];
    // Moving the detected table: cell 1's note follows.
    let id = p.move_region(rf(10.0, 10.0, 60.0, 40.0), rf(80.0, 60.0, 60.0, 40.0), "Moved", "").unwrap();
    assert_eq!(p.notes[0].shape, editstudio_core::Shape::Point { at: Point::new(90, 70) });
    let movement_note = p.notes.iter().find(|n| n.id == id).unwrap();
    assert_eq!(movement_note.movement_source, Some(rf(10.0, 10.0, 60.0, 40.0)));
    // Moving it again (from where it is now) updates the same movement and note.
    let again = p.move_region(rf(80.0, 60.0, 60.0, 40.0), rf(90.0, 70.0, 60.0, 40.0), "Moved", "Lower").unwrap();
    assert_eq!(again, id);
    assert_eq!(layout_movements(p.layout.as_ref().unwrap()).len(), 1);
    let items = export(&Review { title: "t".into(), notes: vec![], pages: vec![p.clone()], ..Default::default() }).json["pages"][0]
        ["items"]
        .clone();
    let mv = items.as_array().unwrap().iter().find(|i| i["kind"] == "move").unwrap().clone();
    assert_eq!(mv["label"], "Table");
    assert_eq!(mv["comment"], "Lower");
    assert_eq!(mv["to"], json!({ "x": 90, "y": 70, "w": 60, "h": 40 }));
    // Naming it by where it started (now a hole) still means the same block.
    assert_eq!(p.move_region(rf(10.0, 10.0, 60.0, 40.0), rf(95.0, 75.0, 60.0, 40.0), "Moved", "").unwrap(), id);
    assert_eq!(layout_movements(p.layout.as_ref().unwrap()).len(), 1);
    // A hand-made cut where nothing was detected.
    p.move_region(rf(100.0, 5.0, 20.0, 20.0), rf(0.0, 100.0, 20.0, 20.0), "Badge", "").unwrap();
    assert_eq!(layout_movements(p.layout.as_ref().unwrap()).len(), 2);
    // Moving a block outside the canvas is rejected.
    assert!(p.move_region(rf(500.0, 500.0, 10.0, 10.0), rf(0.0, 0.0, 10.0, 10.0), "x", "").is_err());
}

#[test]
fn bundles_carry_an_annotated_page_and_close_ups() {
    let mut p = page("home");
    p.candidates = table();
    p.notes = vec![Note::point(Point::new(20, 20), "Icon"), Note::global("Whole page")];
    p.move_region(rf(10.0, 10.0, 60.0, 40.0), rf(80.0, 60.0, 60.0, 40.0), "Moved", "").unwrap();
    let bundle = export(&Review { title: "t".into(), notes: vec![], pages: vec![p], ..Default::default() });
    let page = &bundle.json["pages"][0];
    assert_eq!(page["images"]["annotated"], "pages/home/annotated.png");
    let annotated = image::load_from_memory(&bundle.files["pages/home/annotated.png"]).unwrap();
    assert_eq!(
        (annotated.width(), annotated.height()),
        (page["size"]["w"].as_u64().unwrap() as u32, page["size"]["h"].as_u64().unwrap() as u32)
    );
    for item in page["items"].as_array().unwrap() {
        match item["kind"].as_str().unwrap() {
            "page" => assert!(item.get("crop").is_none()),
            _ => {
                let path = item["crop"].as_str().unwrap();
                assert_eq!(path, format!("pages/home/items/{}.png", item["n"]));
                assert!(image::load_from_memory(&bundle.files[path]).is_ok());
            }
        }
    }
}

#[test]
fn marked_areas_carry_the_text_read_in_them() {
    let mut home = page("home");
    home.notes = vec![
        Note::rect(Rect::new(10, 20, 30, 40), "Bolder"),
        Note::point(Point::new(12, 34), "Wrong icon"),
        Note::rect(Rect::new(150, 110, 50, 50), "Runs off the page"),
    ];
    let review = Review { title: "t".into(), pages: vec![home], ..Default::default() };
    // The reader sees exactly the area, cut to the page.
    let read = |image: &RgbaImage| Some(format!("{}x{}", image.width(), image.height()));
    let bundle = export_review_with(&review, Some(&read)).unwrap();
    let items = &bundle.json["pages"][0]["items"];
    assert_eq!(items[0]["screenText"], "30x40");
    assert!(items[1].get("screenText").is_none(), "a point marks no area");
    assert_eq!(items[2]["screenText"], "10x10");
    // No reader, no text: the default export does not read.
    assert!(export(&review).json["pages"][0]["items"][0].get("screenText").is_none());
}

#[test]
fn a_screenshot_the_person_brought_in_is_a_page_even_without_notes() {
    let mut home = page("home");
    home.notes = vec![Note::point(Point::new(12, 34), "Like the reference")];
    let mut reference = page("pasted");
    reference.context = Some(json!({ "addedBy": "reviewer" }));
    let review = Review { pages: vec![home, reference, page("settings")], ..Default::default() };
    let bundle = export(&review);
    let ids: Vec<&str> = bundle.json["pages"].as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["home", "pasted"]);
    assert_eq!(bundle.json["pages"][1]["context"]["addedBy"], "reviewer");
    assert!(bundle.files.contains_key("pages/pasted/original.png"));
    assert_eq!(bundle.json["unchangedPages"], json!([{ "id": "settings", "title": "SETTINGS" }]));
}

#[test]
fn hidden_areas_are_pixelated_for_good_and_the_agent_is_told() {
    let mut home = page("home");
    let before = home.image.clone();
    // Clipped to the 160 x 120 page.
    let area = home.hide(Rect::new(130, 90, 60, 60)).expect("on the page");
    assert_eq!(area, Rect::new(130, 90, 30, 30));
    assert!(home.hide(Rect::new(500, 500, 10, 10)).is_none(), "nothing to hide off the page");
    // Blocks of one color inside, the rest untouched.
    assert_eq!(home.image.get_pixel(130, 90), home.image.get_pixel(139, 99));
    assert_ne!(home.image.get_pixel(130, 90), before.get_pixel(130, 90));
    assert_eq!(home.image.get_pixel(129, 89), before.get_pixel(129, 89));

    let dir = std::env::temp_dir().join(format!("editstudio-hidden-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    home.notes = vec![Note::point(Point::new(12, 34), "Fine")];
    let review = Review { pages: vec![home.clone()], ..Default::default() };
    editstudio_core::project::save_project(&review, &dir).unwrap();
    let loaded = editstudio_core::project::load_project(&dir).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(loaded.pages[0].hidden, [area]);
    assert_eq!(loaded.pages[0].image, home.image, "the pixelated screenshot is what is kept");

    let bundle = export(&loaded);
    assert_eq!(bundle.json["pages"][0]["hidden"], json!([{ "x": 130, "y": 90, "w": 30, "h": 30 }]));
}

#[test]
fn a_note_points_the_agent_at_the_image_the_person_attached() {
    let mut home = page("home");
    let mut note = Note::rect(Rect::new(10, 10, 40, 30), "Put this icon here");
    note.embedded_image_id = Some("icon".into());
    home.notes = vec![note];
    let mut icon = page("icon");
    icon.context = Some(json!({ "addedBy": "reviewer" }));
    let mut review = Review { pages: vec![home, icon], ..Default::default() };

    let bundle = export(&review);
    let item = &bundle.json["pages"][0]["items"][0];
    assert_eq!(item["reference"], json!({ "page": "icon", "image": "pages/icon/original.png" }));
    assert!(bundle.files.contains_key("pages/icon/original.png"), "the image it points at is in the bundle");

    review.pages[1].removed = true;
    let bundle = export(&review);
    assert!(bundle.json["pages"][0]["items"][0].get("reference").is_none(), "no pointer to a page left out");
}

#[test]
fn a_line_keeps_the_pen_it_was_drawn_with() {
    use editstudio_core::{Pen, PenSize, Shape};
    let mut p = page("home");
    let blue = Pen::new("#0A84FF", PenSize::Thick).unwrap();
    assert_eq!(blue.color, "#0a84ff");
    p.notes = vec![
        Note::new(Shape::Stroke { points: vec![Point::new(20, 60), Point::new(140, 60)], pen: Some(blue) }, "Underline"),
        Note::stroke(vec![Point::new(20, 100), Point::new(140, 100)], "Default pen"),
    ];
    let bundle = export(&Review { title: "t".into(), notes: vec![], pages: vec![p], ..Default::default() });
    let items = &bundle.json["pages"][0]["items"];
    assert_eq!(items[0]["pen"], json!({ "color": "#0a84ff", "size": "thick" }));
    assert!(items[1].get("pen").is_none());
    // The annotated page draws the line in its color.
    let annotated = image::load_from_memory(&bundle.files["pages/home/annotated.png"]).unwrap().to_rgba8();
    assert_eq!(annotated.get_pixel(80, 60).0, [10, 132, 255, 255]);
    assert_eq!(annotated.get_pixel(80, 100).0, [229, 72, 77, 255]);
    assert!(Pen::new("blue", PenSize::Thin).is_none());
}
