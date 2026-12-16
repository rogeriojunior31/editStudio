use editstudio_core::{Candidate, CandidatePicker, Handle, History, Note, Point, Rect, Size, Target};

fn p(x: i32, y: i32) -> Point {
    Point::new(x, y)
}

fn r(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect::new(x, y, w, h)
}

fn manual(rects: &[Rect]) -> Vec<Candidate> {
    rects.iter().map(|&b| Candidate::new(b, Target::manual())).collect()
}

fn bounds(picker: &CandidatePicker) -> Rect {
    picker.current().expect("a region on offer").bounds
}

#[test]
fn drag_and_move_rects() {
    assert_eq!(Rect::from_drag(p(220, 80), p(-5, 15), Size::new(200, 100)), r(0, 15, 200, 65));
    assert_eq!(r(20, 20, 60, 40).moved(p(300, -50), Size::new(100, 100), None), r(40, 0, 60, 40));
    assert_eq!(
        r(20, 20, 60, 40).moved(p(-100, -100), Size::new(100, 100), Some(Handle::BottomRight)),
        r(20, 20, 1, 1)
    );
}

#[test]
fn degenerate_bounds_do_not_panic() {
    let big = r(0, 0, 300, 300);
    let _ = big.moved(p(5, 5), Size::new(100, 100), None);
    let _ = r(0, 0, 0, 0).moved(p(5, 5), Size::new(100, 100), Some(Handle::TopLeft));
}

#[test]
fn all_containing_regions() {
    let cs = manual(&[r(0, 0, 100, 100), r(10, 10, 10, 10), r(15, 0, 35, 30), r(5, 5, 45, 45)]);
    let mut picker = CandidatePicker::new();
    picker.update(&cs, p(16, 16), false, false);
    assert_eq!(picker.count(), 4);
    assert_eq!(bounds(&picker), r(10, 10, 10, 10));
    picker.step(1);
    assert_eq!(bounds(&picker), r(15, 0, 35, 30));
    picker.update(&cs, p(17, 17), false, false);
    assert_eq!(picker.level(), 2);
    picker.step(1);
    assert_eq!(bounds(&picker), r(5, 5, 45, 45));
    picker.step(1);
    assert_eq!(bounds(&picker), r(0, 0, 100, 100));
    picker.step(1);
    assert_eq!(picker.level(), 4);
    for _ in 0..10 {
        picker.step(-1);
    }
    assert_eq!(picker.level(), 1);
    picker.step(0);
    assert_eq!(picker.level(), 1);
    picker.update(&cs, p(100, 100), false, false);
    assert!(picker.current().is_none());
    picker.step(1);
    assert!(picker.current().is_none());
}

const CELL1: Rect = Rect::new(10, 10, 20, 20);
const ROW12: Rect = Rect::new(10, 10, 40, 20);
const CELL3: Rect = Rect::new(10, 30, 20, 20);
const ROW34: Rect = Rect::new(10, 30, 40, 20);
const LOWER3456: Rect = Rect::new(10, 30, 40, 40);
const ENTIRE: Rect = Rect::new(10, 10, 40, 60);

fn table() -> Vec<Candidate> {
    manual(&[LOWER3456, ROW12, CELL1, ENTIRE, CELL3, ROW34])
}

#[test]
fn table_region_selection() {
    let cs = table();
    let mut picker = CandidatePicker::new();
    picker.update(&cs, p(15, 15), false, false);
    assert_eq!(picker.count(), 3);
    assert_eq!(bounds(&picker), CELL1);
    picker.step(1);
    assert_eq!(bounds(&picker), ROW12);
    picker.step(1);
    assert_eq!(bounds(&picker), ENTIRE);
    picker.forget();
    picker.update(&cs, p(15, 35), false, false);
    assert_eq!(picker.count(), 4);
    assert_eq!(bounds(&picker), CELL3);
    for expected in [ROW34, LOWER3456, ENTIRE] {
        picker.step(1);
        assert_eq!(bounds(&picker), expected);
    }
    picker.update(&cs, p(16, 35), false, false);
    assert_eq!(bounds(&picker), ENTIRE);
    for expected in [LOWER3456, ROW34, CELL3] {
        picker.step(-1);
        assert_eq!(bounds(&picker), expected);
    }
}

#[test]
fn the_level_picked_with_the_wheel_is_kept() {
    let cs = table();
    let mut picker = CandidatePicker::new();
    picker.update(&cs, p(15, 15), false, false);
    assert_eq!(bounds(&picker), CELL1);
    picker.step(1);
    assert_eq!(bounds(&picker), ROW12);
    picker.update(&cs, p(15, 35), false, false);
    assert_eq!(bounds(&picker), ROW34);
    // Where that level no longer exists, the outermost one is offered.
    picker.update(&cs, p(15, 15), false, false);
    assert_eq!(bounds(&picker), ROW12);
    picker.forget();
    picker.update(&cs, p(15, 35), false, false);
    assert_eq!(bounds(&picker), CELL3);
    picker.step(1);
    assert_eq!(bounds(&picker), ROW34);
    picker.update(&cs, p(15, 15), false, false);
    assert_eq!(bounds(&picker), ROW12);
}

#[test]
fn a_region_is_kept_while_the_pointer_is_fine_tuned() {
    let cs = table();
    let mut picker = CandidatePicker::new();
    picker.update(&cs, p(35, 15), false, false);
    assert_eq!(bounds(&picker), ROW12);
    picker.update(&cs, p(15, 15), true, false);
    assert_eq!(bounds(&picker), ROW12);
    picker.update(&cs, p(25, 25), true, false);
    assert_eq!(bounds(&picker), ROW12);
    picker.update(&cs, p(12, 12), false, false);
    assert_eq!(bounds(&picker), CELL1);
    picker.update(&cs, p(15, 35), false, false);
    assert_eq!(bounds(&picker), CELL3);
    picker.update(&cs, p(25, 35), true, false);
    assert_eq!(bounds(&picker), CELL3);
}

#[test]
fn equal_area_and_duplicate_regions() {
    let native = Target { source: "uia".into(), ..Target::manual() };
    let visual = Target { source: "vision".into(), ..Target::manual() };
    let (tall, wide, larger) = (r(5, 0, 20, 40), r(0, 5, 40, 20), r(0, 0, 50, 50));
    let mut cs = vec![
        Candidate::new(tall, native),
        Candidate::new(wide, visual.clone()),
        Candidate::new(tall, visual.clone()),
        Candidate::new(larger, visual.clone()),
    ];
    let mut picker = CandidatePicker::new();
    picker.update(&cs, p(15, 15), false, false);
    assert_eq!(picker.count(), 3);
    assert_eq!(bounds(&picker), tall);
    assert_eq!(picker.current().unwrap().target.source, "uia");
    picker.step(1);
    assert_eq!(bounds(&picker), wide);
    // A new small candidate must not reset an already selected region.
    cs.insert(0, Candidate::new(r(12, 12, 10, 10), visual));
    picker.update(&cs, p(16, 15), false, false);
    assert_eq!(picker.count(), 4);
    assert_eq!(bounds(&picker), wide);
    assert_eq!(picker.level(), 3);
    picker.step(1);
    assert_eq!(bounds(&picker), larger);
    picker.reset();
    picker.forget();
    picker.update(&cs, p(16, 15), false, false);
    assert_eq!(bounds(&picker), r(12, 12, 10, 10));
}

#[test]
fn window_container_preference() {
    let window = Target { source: "window".into(), ..Target::manual() };
    let cs = vec![Candidate::new(r(10, 10, 10, 10), Target::manual()), Candidate::new(r(0, 0, 100, 100), window)];
    let mut picker = CandidatePicker::new();
    picker.update(&cs, p(15, 15), false, true);
    assert_eq!(bounds(&picker), r(0, 0, 100, 100));
    picker.toggle_window();
    assert_eq!(bounds(&picker), r(10, 10, 10, 10));
    picker.toggle_window();
    assert_eq!(bounds(&picker), r(0, 0, 100, 100));
}

#[test]
fn history() {
    let first = vec![Note::point(p(1, 1), "initial")];
    let mut second = first.clone();
    second[0].comment = "edited".into();
    let mut history = History::default();
    history.push(first.clone());
    assert_eq!(history.undo(second.clone())[0].comment, "initial");
    assert_eq!(history.redo(first.clone())[0].comment, "edited");
    history.undo(second);
    history.push(first);
    assert!(!history.can_redo());
}
