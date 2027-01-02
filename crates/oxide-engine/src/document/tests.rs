use super::*;
use crate::{Brush, DabMode, PaintMode, Stroke};

const RED: Color = Color::rgb(1.0, 0.0, 0.0);

fn paint_dot(doc: &mut Document, x: f32, y: f32, color: Color) {
    doc.begin_stroke();
    let brush = Brush { color, ..Brush::default() };
    Stroke::begin(doc.active_canvas(), &brush, DabMode::Paint, x, y);
    doc.end_stroke();
}

#[test]
fn new_document_shows_paper() {
    let mut doc = Document::new(8, 8, Color::WHITE);
    assert_eq!(doc.composite_pixel(3, 3), Some(Color::WHITE));
    assert_eq!(doc.take_dirty(), Some(doc.bounds()));
    assert_eq!(doc.take_dirty(), None);
}

#[test]
fn average_sample_mixes_neighbors() {
    let mut doc = Document::new(20, 20, Color::WHITE);
    // Black on the left half, white paper on the right.
    doc.active_canvas().set_pixels((0..20 * 20).map(|i| if i % 20 < 10 { [0.0, 0.0, 0.0, 1.0] } else { [0.0; 4] }).collect(), None);
    assert_eq!(doc.composite_average(9, 5, 1), doc.composite_pixel(9, 5), "size 1 is one pixel");
    // 3x3 on the last black column (x = 9) covers x = 8..=10: 2 black, 1 white.
    let c = doc.composite_average(9, 5, 3).unwrap();
    assert!((c.r - 1.0 / 3.0).abs() < 1e-5, "2/3 black + 1/3 white, got {}", c.r);
    // At the corner the square is cut off, not padded.
    assert_eq!(doc.composite_average(0, 0, 5), Some(Color::BLACK));
    assert_eq!(doc.composite_average(20, 0, 3), None, "outside the painting");
}

#[test]
fn hidden_layer_does_not_show() {
    let mut doc = Document::new(20, 20, Color::WHITE);
    paint_dot(&mut doc, 10.0, 10.0, Color::BLACK);
    assert_eq!(doc.composite_pixel(10, 10), Some(Color::BLACK));
    doc.toggle_visible(0);
    assert_eq!(doc.composite_pixel(10, 10), Some(Color::WHITE));
}

#[test]
fn top_layer_covers_bottom_layer() {
    let mut doc = Document::new(20, 20, Color::WHITE);
    paint_dot(&mut doc, 10.0, 10.0, Color::BLACK);
    doc.add_layer();
    paint_dot(&mut doc, 10.0, 10.0, RED);
    assert_eq!(doc.composite_pixel(10, 10), Some(RED));

    // Move red below black: black wins.
    doc.move_active_layer(-1);
    assert_eq!(doc.composite_pixel(10, 10), Some(Color::BLACK));
}

#[test]
fn erasing_reveals_paper() {
    let mut doc = Document::new(20, 20, Color::WHITE);
    let brush = Brush::default();
    doc.active_canvas().dab(10.0, 10.0, &brush, DabMode::Paint);
    doc.active_canvas().dab(10.0, 10.0, &brush, DabMode::Erase);
    assert_eq!(doc.composite_pixel(10, 10), Some(Color::WHITE));
}

#[test]
fn cannot_delete_last_layer() {
    let mut doc = Document::new(4, 4, Color::WHITE);
    doc.delete_active_layer();
    assert_eq!(doc.layers().len(), 1);
}

#[test]
fn undo_and_redo_a_stroke() {
    let mut doc = Document::new(20, 20, Color::WHITE);
    paint_dot(&mut doc, 10.0, 10.0, Color::BLACK);
    assert_eq!(doc.undo_description(), Some("Paint"));

    doc.undo();
    assert_eq!(doc.composite_pixel(10, 10), Some(Color::WHITE));
    assert_eq!(doc.undo_description(), None);

    doc.redo();
    assert_eq!(doc.composite_pixel(10, 10), Some(Color::BLACK));
}

#[test]
fn undo_steps_back_one_stroke_at_a_time() {
    let mut doc = Document::new(30, 20, Color::WHITE);
    paint_dot(&mut doc, 5.0, 10.0, Color::BLACK);
    paint_dot(&mut doc, 25.0, 10.0, RED);
    doc.undo();
    assert_eq!(doc.composite_pixel(25, 10), Some(Color::WHITE));
    assert_eq!(doc.composite_pixel(5, 10), Some(Color::BLACK));
}

#[test]
fn new_edit_clears_redo() {
    let mut doc = Document::new(20, 20, Color::WHITE);
    paint_dot(&mut doc, 10.0, 10.0, Color::BLACK);
    doc.undo();
    paint_dot(&mut doc, 5.0, 5.0, RED);
    assert_eq!(doc.redo_description(), None);
}

#[test]
fn undo_layer_delete_brings_it_back_with_its_paint() {
    let mut doc = Document::new(20, 20, Color::WHITE);
    doc.add_layer();
    paint_dot(&mut doc, 10.0, 10.0, RED);
    doc.delete_active_layer();
    assert_eq!(doc.layers().len(), 1);
    assert_eq!(doc.composite_pixel(10, 10), Some(Color::WHITE));

    doc.undo();
    assert_eq!(doc.layers().len(), 2);
    assert_eq!(doc.composite_pixel(10, 10), Some(RED));

    doc.redo();
    assert_eq!(doc.layers().len(), 1);
}

#[test]
fn undo_add_move_rename_visibility() {
    let mut doc = Document::new(10, 10, Color::WHITE);
    doc.add_layer();
    doc.rename_layer(1, "Ink".into());
    doc.move_active_layer(-1);
    doc.toggle_visible(0);
    assert_eq!(doc.layers()[0].name, "Ink");
    assert!(!doc.layers()[0].visible);

    doc.undo(); // visibility
    assert!(doc.layers()[0].visible);
    doc.undo(); // move
    assert_eq!(doc.layers()[1].name, "Ink");
    doc.undo(); // rename
    assert_eq!(doc.layers()[1].name, "Layer 2");
    doc.undo(); // add
    assert_eq!(doc.layers().len(), 1);
}

#[test]
fn drag_layer_far_and_into_a_group_is_one_undo_step() {
    let mut doc = Document::new(10, 10, Color::WHITE);
    for _ in 0..3 {
        doc.add_layer(); // Layers 1..4, bottom to top
    }
    let names = |doc: &Document| doc.layers().iter().map(|l| l.name.clone()).collect::<Vec<_>>();
    // Group the top two.
    doc.set_active(3);
    let gid = doc.group_active_layer().unwrap();
    doc.set_active(2);
    doc.move_active_layer(1); // Layer 3 joins (in place)
    assert_eq!(doc.layers()[2].group, Some(gid));

    // Drag the bottom layer to the top of the group, into it.
    assert!(doc.move_layer_to(0, 3, Some(gid)));
    assert_eq!(names(&doc), ["Layer 2", "Layer 3", "Layer 4", "Layer 1"]);
    assert_eq!(doc.layers()[3].group, Some(gid));
    assert_eq!(doc.active_index(), 3);
    doc.undo();
    assert_eq!(names(&doc), ["Layer 1", "Layer 2", "Layer 3", "Layer 4"]);
    assert_eq!(doc.layers()[0].group, None);
    assert_eq!(doc.layers()[3].group, Some(gid), "the others keep their group");
    doc.redo();
    assert_eq!(names(&doc), ["Layer 2", "Layer 3", "Layer 4", "Layer 1"]);
    assert_eq!(doc.layers()[3].group, Some(gid));

    // Drag it back down and out; dropping in place in the same group is nothing.
    assert!(!doc.move_layer_to(3, 3, Some(gid)));
    assert!(doc.move_layer_to(3, 0, None));
    assert_eq!(names(&doc), ["Layer 1", "Layer 2", "Layer 3", "Layer 4"]);
    assert_eq!(doc.layers()[0].group, None);
    // Leaving a group without moving.
    assert!(doc.move_layer_to(3, 3, None));
    assert_eq!(doc.undo_description(), Some("Move layer out of group"));
}

#[test]
fn drag_a_whole_group_keeps_its_order_and_is_one_undo_step() {
    let mut doc = Document::new(10, 10, Color::WHITE);
    for _ in 0..4 {
        doc.add_layer(); // Layers 1..5, bottom to top
    }
    let names = |doc: &Document| doc.layers().iter().map(|l| l.name.clone()).collect::<Vec<_>>();
    // Group Layers 2 and 3 (indices 1 and 2).
    doc.set_active(2);
    let gid = doc.group_active_layer().unwrap();
    doc.set_active(1);
    doc.move_active_layer(1); // Layer 2 joins in place
    assert_eq!(doc.group_span(gid), Some((1, 2)));

    // To the top, with an outside layer current.
    doc.set_active(4);
    assert!(doc.move_group_to(gid, 5));
    assert_eq!(names(&doc), ["Layer 1", "Layer 4", "Layer 5", "Layer 2", "Layer 3"]);
    assert_eq!(doc.group_span(gid), Some((3, 4)));
    assert_eq!(doc.layers()[doc.active_index()].name, "Layer 5", "the current layer stays current");
    assert_eq!(doc.undo_description(), Some("Move group"));
    doc.undo();
    assert_eq!(names(&doc), ["Layer 1", "Layer 2", "Layer 3", "Layer 4", "Layer 5"]);
    doc.redo();
    assert_eq!(names(&doc), ["Layer 1", "Layer 4", "Layer 5", "Layer 2", "Layer 3"]);

    // To the bottom, with a member current; in place does nothing.
    doc.set_active(4);
    assert!(!doc.move_group_to(gid, 3) && !doc.move_group_to(gid, 5));
    assert!(doc.move_group_to(gid, 0));
    assert_eq!(names(&doc), ["Layer 2", "Layer 3", "Layer 1", "Layer 4", "Layer 5"]);
    assert_eq!(doc.layers()[doc.active_index()].name, "Layer 3");
    assert!(doc.layers()[..2].iter().all(|l| l.group == Some(gid)));
}

#[test]
fn slider_drag_is_one_undo_step() {
    let mut doc = Document::new(10, 10, Color::WHITE);
    for step in 1..=10 {
        doc.set_opacity(0, 1.0 - step as f32 * 0.05);
    }
    doc.seal_history();
    assert_eq!(doc.layers()[0].opacity, 0.5);
    doc.undo();
    assert_eq!(doc.layers()[0].opacity, 1.0);
    assert_eq!(doc.undo_description(), None);
}

fn paint_wet_dot(doc: &mut Document, x: f32, y: f32) {
    doc.begin_stroke();
    let oily = Brush { oiliness: 0.5, loading: 0.8, ..Brush::default() };
    let mut stroke = Stroke::begin(doc.active_canvas(), &oily, DabMode::Paint, x, y);
    stroke.finish(doc.active_canvas(), &oily);
    doc.end_stroke();
}

#[test]
fn dry_layer_locks_paint_and_can_be_undone() {
    let mut doc = Document::new(20, 20, Color::WHITE);
    paint_wet_dot(&mut doc, 10.0, 10.0);
    assert!(doc.layers()[0].canvas.has_wet_paint());
    let looks = doc.composite_pixel(10, 10).unwrap();

    doc.dry_layer();
    assert!(!doc.layers()[0].canvas.has_wet_paint());
    let after = doc.composite_pixel(10, 10).unwrap();
    assert!((after.r - looks.r).abs() < 1e-5, "drying must not change how it looks: {looks:?} -> {after:?}");
    assert_eq!(doc.undo_description(), Some("Dry layer"));

    doc.undo();
    assert!(doc.layers()[0].canvas.has_wet_paint());
    doc.redo();
    assert!(!doc.layers()[0].canvas.has_wet_paint());

    doc.rewet_layer();
    assert!(doc.layers()[0].canvas.has_wet_paint());
}

#[test]
fn undoing_a_stroke_restores_wetness() {
    let mut doc = Document::new(20, 20, Color::WHITE);
    paint_wet_dot(&mut doc, 10.0, 10.0);
    doc.undo();
    assert!(!doc.layers()[0].canvas.has_wet_paint());
    doc.redo();
    assert!(doc.layers()[0].canvas.has_wet_paint());
}

#[test]
fn drying_already_dry_paint_is_not_an_undo_step() {
    let mut doc = Document::new(20, 20, Color::WHITE);
    paint_dot(&mut doc, 10.0, 10.0, Color::BLACK); // dry medium
    doc.dry_all();
    assert_eq!(doc.undo_description(), Some("Paint"));
}

#[test]
fn surface_change_is_undoable_and_lights_the_paper() {
    use crate::PaperKind;
    let mut doc = Document::new(64, 64, Color::WHITE);
    let flat = doc.composite_rgba8(doc.bounds());
    assert!(flat.iter().all(|&b| b == 255), "smooth paper is plain white");

    doc.set_surface(PaperSettings { kind: PaperKind::Canvas, depth: 0.6, ..PaperSettings::default() });
    doc.seal_history();
    let textured = doc.composite_rgba8(doc.bounds());
    assert!(textured.iter().any(|&b| b < 240), "canvas weave should show as light and shadow");
    assert_eq!(doc.undo_description(), Some("Paper texture"));

    doc.undo();
    assert_eq!(doc.surface().settings(), PaperSettings::flat());
}

#[test]
fn grainy_brush_skips_valleys_on_rough_paper() {
    use crate::{DabStyle, PaperKind, Wetness};
    let rough = PaperSettings { kind: PaperKind::Rough, depth: 1.0, ..PaperSettings::default() };
    let mut doc = Document::with_surface(128, 128, Color::WHITE, rough);
    let pencil = Brush { radius: 60.0, hardness: 1.0, grain: 1.0, ..Brush::default() };
    let light_touch = DabStyle {
        color: Color::BLACK,
        opacity: 1.0,
        mode: DabMode::Paint,
        wetness: Wetness::Dry,
        texture: None,
        reach: 0.4,
        pigment: None,
        relief: None,
        bands: None,
        flow: None,
    };
    doc.active_canvas().dab_with(64.0, 64.0, &pencil, &light_touch);
    let covered = (0..128 * 128).filter(|&i| doc.layers()[0].canvas.dry_pixels()[i][3] > 0.5).count();
    // Some of the area gets paint (peaks), some doesn't (valleys).
    let disc = (std::f32::consts::PI * 60.0 * 60.0) as usize;
    assert!(covered > disc / 10 && covered < disc * 9 / 10, "covered {covered} of ~{disc}");
}

#[test]
fn export_without_paper_is_transparent_where_unpainted() {
    let mut doc = Document::new(20, 20, Color::WHITE);
    paint_dot(&mut doc, 10.0, 10.0, Color::rgb(1.0, 0.0, 0.0));
    let with_paper = doc.composite_rgba_f32(doc.bounds(), true);
    let without = doc.composite_rgba_f32(doc.bounds(), false);
    assert_eq!(with_paper[0], [1.0, 1.0, 1.0, 1.0], "corner shows the paper");
    assert_eq!(without[0][3], 0.0, "corner is transparent without paper");
    assert_eq!(without[10 * 20 + 10], [1.0, 0.0, 0.0, 1.0], "paint stays");
}

#[test]
fn duplicate_merge_and_clear_are_undoable() {
    let mut doc = Document::new(20, 20, Color::WHITE);
    paint_dot(&mut doc, 6.0, 10.0, Color::BLACK);
    doc.duplicate_active_layer();
    assert_eq!(doc.layers().len(), 2);
    assert_eq!(doc.layers()[1].name, "Layer 1 copy");
    assert_eq!(doc.undo_description(), Some("Duplicate layer"));

    doc.add_layer();
    paint_dot(&mut doc, 14.0, 10.0, RED);
    let looks = (doc.composite_pixel(6, 10), doc.composite_pixel(14, 10));
    assert!(doc.merge_down());
    assert_eq!(doc.layers().len(), 2);
    assert_eq!((doc.composite_pixel(6, 10), doc.composite_pixel(14, 10)), looks, "merging doesn't change the picture");
    doc.undo();
    assert_eq!(doc.layers().len(), 3, "undo brings the merged layer back");
    doc.redo();
    assert_eq!(doc.layers().len(), 2);

    assert!(doc.merge_visible());
    assert_eq!(doc.layers().len(), 1);
    assert_eq!((doc.composite_pixel(6, 10), doc.composite_pixel(14, 10)), looks);
    doc.undo();
    assert_eq!(doc.layers().len(), 2);

    assert!(doc.clear_active_layer());
    doc.undo();
    assert_eq!(doc.composite_pixel(14, 10), Some(RED), "clear is undoable");
}

#[test]
fn merge_visible_never_splits_a_group() {
    // From the bottom up: three layers in a group, and one over them.
    let mut doc = Document::new(20, 20, Color::WHITE);
    for _ in 0..3 {
        doc.add_layer();
    }
    doc.set_active(0);
    let gid = doc.group_active_layer().unwrap();
    assert!(doc.move_layer_to(1, 1, Some(gid)) && doc.move_layer_to(2, 2, Some(gid)));
    doc.set_active(1);
    paint_dot(&mut doc, 6.0, 10.0, Color::BLACK);
    doc.set_active(3);
    paint_dot(&mut doc, 14.0, 10.0, RED);
    let groups = |doc: &Document| doc.layers().iter().map(|l| l.group).collect::<Vec<_>>();
    let g = Some(gid);

    // Hidden layers of the group under and over the visible one.
    doc.toggle_visible(0);
    doc.toggle_visible(2);
    let looks = (doc.composite_pixel(6, 10), doc.composite_pixel(14, 10));
    assert!(doc.merge_visible());
    assert_eq!(groups(&doc), [None, g, g], "the group stays together, over the merged layer");
    assert_eq!(doc.active_index(), 0);
    assert_eq!((doc.composite_pixel(6, 10), doc.composite_pixel(14, 10)), looks);
    doc.undo();
    assert_eq!(groups(&doc), [g, g, g, None], "one undo step");
    doc.redo();
    assert_eq!(groups(&doc), [None, g, g]);
    doc.undo();

    // Hidden layers only under it: the merged layer keeps its place.
    doc.toggle_visible(2);
    assert!(doc.merge_visible());
    assert_eq!(groups(&doc), [g, None]);
}

#[test]
fn transform_previews_applies_and_undoes() {
    let mut doc = Document::new(40, 20, Color::WHITE);
    paint_dot(&mut doc, 10.0, 10.0, RED);
    assert_eq!(doc.begin_transform().map(|b| b.x0 < 10 && b.x1 > 10), Some(true));
    doc.preview_transform(&Transform { dx: 20.0, ..Transform::default() });
    assert_eq!(doc.composite_pixel(30, 10), Some(RED), "moved");
    assert!(doc.cancel_transform());
    assert_eq!(doc.composite_pixel(10, 10), Some(RED), "cancel puts it back");

    doc.begin_transform();
    doc.preview_transform(&Transform { dx: 20.0, ..Transform::default() });
    assert!(doc.apply_transform());
    assert_eq!(doc.undo_description(), Some("Transform"));
    doc.undo();
    assert_eq!(doc.composite_pixel(10, 10), Some(RED));
    assert_ne!(doc.composite_pixel(30, 10), Some(RED));

    // Undo during a transform cancels it rather than undoing the step before.
    doc.redo();
    doc.begin_transform();
    doc.preview_transform(&Transform { dy: 5.0, ..Transform::default() });
    doc.undo();
    assert!(!doc.is_transforming());
    assert_eq!(doc.composite_pixel(30, 10), Some(RED));

    doc.add_layer();
    assert!(doc.transform_layer(Transform::default(), None).is_err(), "empty layer");
}

#[test]
fn impasto_is_lit_undoable_and_moves_with_transform() {
    let mut doc = Document::new(80, 40, Color::WHITE);
    let oil = Brush { radius: 6.0, impasto: 1.0, loading: 1.0, wet_medium: true, color: RED, ..Brush::default() };
    doc.begin_stroke();
    let mut stroke = Stroke::begin(doc.active_canvas(), &oil, DabMode::Paint, 10.0, 20.0);
    stroke.line_to(doc.active_canvas(), &oil, 40.0, 20.0);
    stroke.finish(doc.active_canvas(), &oil);
    doc.end_stroke();
    assert!(doc.layers()[0].canvas.relief()[20 * 80 + 25] > 0.3);

    // Lit: the edge facing the top-left light is brighter than the far edge.
    let lit = doc.composite_rgba8(doc.bounds());
    let red_at = |bytes: &[u8], x: usize, y: usize| bytes[(y * 80 + x) * 4] as i32 + bytes[(y * 80 + x) * 4 + 1] as i32;
    // Rows 15 and 24 are the same distance from the stroke's center (y = 20).
    let (near, far) = (red_at(&lit, 25, 15), red_at(&lit, 25, 24));
    assert!(near > far + 10, "lit side {near} vs shadow side {far}");
    // Impasto depth 0: flat again.
    doc.set_surface(PaperSettings { impasto_depth: 0.0, ..doc.surface().settings() });
    let flat = doc.composite_rgba8(doc.bounds());
    assert_eq!(red_at(&flat, 25, 15), red_at(&flat, 25, 24));
    doc.undo();

    // Undoing the stroke removes the thickness too.
    doc.undo();
    assert!(doc.layers()[0].canvas.relief().iter().all(|&h| h == 0.0));
    doc.redo();
    assert!(doc.layers()[0].canvas.relief()[20 * 80 + 25] > 0.3);

    // Transform moves the relief with the paint.
    doc.transform_layer(Transform { dx: 30.0, ..Transform::default() }, None).unwrap();
    assert!(doc.layers()[0].canvas.relief()[20 * 80 + 55] > 0.3);
    assert_eq!(doc.layers()[0].canvas.relief()[20 * 80 + 15], 0.0);
}

#[test]
fn a_stroke_plows_through_wet_impasto_but_not_dried_impasto() {
    let oil = Brush { radius: 8.0, impasto: 1.0, loading: 1.0, wet_medium: true, ..Brush::default() };
    let crossing = Brush { impasto: 0.3, color: RED, ..oil.clone() };
    let paint = |doc: &mut Document, brush: &Brush, from: (f32, f32), to: (f32, f32)| {
        doc.begin_stroke();
        let mut stroke = Stroke::begin(doc.active_canvas(), brush, DabMode::Paint, from.0, from.1);
        stroke.line_to(doc.active_canvas(), brush, to.0, to.1);
        stroke.finish(doc.active_canvas(), brush);
        doc.end_stroke();
    };
    // A thick horizontal stroke, then a thinner vertical one across it.
    let setup = |dry_first: bool| {
        let mut doc = Document::new(100, 100, Color::WHITE);
        paint(&mut doc, &oil, (10.0, 50.0), (90.0, 50.0));
        if dry_first {
            doc.dry_layer();
        }
        let before: Vec<f32> = doc.layers()[0].canvas.relief().to_vec();
        paint(&mut doc, &crossing, (50.0, 10.0), (50.0, 90.0));
        (before, doc.layers()[0].canvas.relief().to_vec())
    };
    let at = |r: &[f32], x: usize, y: usize| r[y * 100 + x];

    let (before, after) = setup(false);
    assert!(at(&after, 50, 50) < at(&before, 50, 50) - 0.15, "wet: the crossing stroke scraped a furrow ({} → {})", at(&before, 50, 50), at(&after, 50, 50));
    let ridge = (40..47).map(|x| at(&after, x, 50) - at(&before, x, 50)).fold(f32::MIN, f32::max);
    assert!(ridge > 0.05, "wet: paint pushed up along the crossing stroke's side ({ridge})");

    let (before, after) = setup(true);
    assert!(at(&after, 50, 50) >= at(&before, 50, 50), "dried: nothing scraped away; new paint sits on top");
    assert!(at(&after, 50, 50) > at(&before, 50, 50) + 0.1, "dried: the new paint piles up on the old");
}

#[test]
fn palette_knife_spreads_flat_and_scrapes_only_wet_paint() {
    let knife = Brush {
        radius: 16.0,
        roundness: 0.15,
        hardness: 1.0,
        spacing: 0.03,
        rotation: crate::Rotation::FollowStroke,
        loading: 1.0,
        oiliness: 0.7,
        impasto: 0.9,
        wet_medium: true,
        knife: true,
        color: RED,
        ..Brush::default()
    };
    let stroke = |doc: &mut Document, brush: &Brush, from: (f32, f32), to: (f32, f32)| {
        doc.begin_stroke();
        let mut s = Stroke::begin(doc.active_canvas(), brush, DabMode::Paint, from.0, from.1);
        s.line_to(doc.active_canvas(), brush, to.0, to.1);
        s.finish(doc.active_canvas(), brush);
        doc.end_stroke();
    };
    // Spreading: a flat-topped band (the thickness hardly varies across it).
    let mut doc = Document::new(120, 60, Color::WHITE);
    stroke(&mut doc, &knife, (10.0, 30.0), (110.0, 30.0));
    let relief = |y: usize| doc.layers()[0].canvas.relief()[y * 120 + 60];
    let middle: Vec<f32> = (24..37).map(relief).collect();
    let (lo, hi) = middle.iter().fold((f32::MAX, 0.0f32), |(lo, hi), &h| (lo.min(h), hi.max(h)));
    assert!(lo > 0.6 && hi - lo < 0.05, "flat top: {middle:?}");
    // The paint squeezed out at the blade's edges stands a little higher.
    assert!(relief(22).max(relief(23)) > hi && relief(38).max(relief(37)) > hi, "edge ridges");

    // Scraping: wet paint comes off, dried paint stays.
    let scraper = Brush { loading: 0.0, paint_mode: PaintMode::Blend, ..knife.clone() };
    let paint = Brush { radius: 12.0, loading: 1.0, wet_medium: true, color: RED, ..Brush::default() };
    let mut doc = Document::new(120, 80, Color::WHITE);
    stroke(&mut doc, &paint, (10.0, 20.0), (110.0, 20.0));
    doc.dry_layer();
    stroke(&mut doc, &paint, (10.0, 60.0), (110.0, 60.0));
    stroke(&mut doc, &scraper, (60.0, 2.0), (60.0, 78.0));
    let alpha = |doc: &Document, y: usize| doc.layers()[0].canvas.pixel(60, y).unwrap().a;
    assert!(alpha(&doc, 60) < 0.5, "wet paint scraped off ({})", alpha(&doc, 60));
    assert!(alpha(&doc, 20) > 0.95, "dried paint stays ({})", alpha(&doc, 20));
}

#[test]
fn thick_paint_casts_a_shadow_away_from_the_light() {
    let mut doc = Document::new(100, 100, Color::WHITE);
    doc.set_surface(PaperSettings { light_height: 20.0, shadows: 1.0, ..PaperSettings::flat() });
    let blob = Brush { radius: 10.0, impasto: 1.0, loading: 1.0, wet_medium: true, color: RED, ..Brush::default() };
    doc.begin_stroke();
    let mut stroke = Stroke::begin(doc.active_canvas(), &blob, DabMode::Paint, 50.0, 50.0);
    stroke.finish(doc.active_canvas(), &blob);
    doc.end_stroke();
    // The light is at the top-left (225°): the shadow falls down-right, on bare paper.
    let paper = |doc: &Document, x: usize, y: usize| doc.composite_rgba8(Region::new(x, y, x + 1, y + 1))[1];
    let (lit_side, shadow_side) = (paper(&doc, 39, 39), paper(&doc, 62, 62));
    assert!(shadow_side + 15 < lit_side, "shadow {shadow_side} vs lit {lit_side}");
    doc.set_surface(PaperSettings { shadows: 0.0, ..doc.surface().settings() });
    assert_eq!(paper(&doc, 62, 62), paper(&doc, 39, 39), "no shadows at 0");
}

#[test]
fn each_layer_can_have_its_own_impasto_depth() {
    let mut doc = Document::new(80, 40, Color::WHITE);
    // Thin enough that stronger relief isn't already at the lighting's limits.
    let oil = Brush { radius: 6.0, impasto: 0.15, loading: 1.0, wet_medium: true, color: RED, ..Brush::default() };
    doc.begin_stroke();
    let mut stroke = Stroke::begin(doc.active_canvas(), &oil, DabMode::Paint, 10.0, 20.0);
    stroke.line_to(doc.active_canvas(), &oil, 70.0, 20.0);
    stroke.finish(doc.active_canvas(), &oil);
    doc.end_stroke();
    let edge = |doc: &Document| {
        let px = doc.composite_rgba8(doc.bounds());
        let at = |y: usize| px[(y * 80 + 40) * 4] as i32 + px[(y * 80 + 40) * 4 + 1] as i32;
        (at(15), at(24)) // lit edge, shadow edge (same distance from the middle)
    };
    let (lit, shade) = edge(&doc);
    assert!(lit > shade + 10, "lit with the painting's depth");

    // This layer: flat (depth 0), whatever the painting's setting.
    doc.set_layer_impasto(0, Some(0.0));
    assert_eq!(doc.layer_impasto(0), 0.0);
    let (lit0, shade0) = edge(&doc);
    assert_eq!(lit0, shade0, "a layer with impasto depth 0 looks flat");
    // Deeper than the painting: stronger relief.
    doc.set_layer_impasto(0, Some(1.0));
    let (lit1, shade1) = edge(&doc);
    assert!(lit1 - shade1 > lit - shade, "deeper layer, stronger relief");
    // Both slider moves were one undo step, back to the painting's depth.
    assert_eq!(doc.undo_description(), Some("Layer impasto depth"));
    doc.undo();
    assert_eq!(doc.layers()[0].impasto, None);
    assert_eq!(edge(&doc), (lit, shade));
}

#[test]
fn layer_groups_composite_as_one_picture_and_keep_together() {
    let mut doc = Document::new(20, 20, Color::WHITE);
    paint_dot(&mut doc, 10.0, 10.0, Color::BLACK); // layer 0
    doc.add_layer();
    paint_dot(&mut doc, 10.0, 10.0, RED); // layer 1, exactly over it
    let gid = doc.group_active_layer().unwrap();
    assert_eq!(doc.groups()[0].name, "Group 1");
    // Layer 0 moves up against the group: it joins it (no swap).
    doc.set_active(0);
    doc.move_active_layer(1);
    assert_eq!(doc.layers()[0].group, Some(gid));
    assert_eq!(doc.layers()[0].name, "Layer 1", "joined in place");

    // At 50%, the group fades as one picture: red over black, then half
    // of it — the black underneath doesn't show through the red.
    doc.set_group_opacity(gid, 0.6);
    doc.set_group_opacity(gid, 0.5);
    let p = doc.composite_pixel(10, 10).unwrap();
    assert!((p.r - 1.0).abs() < 0.02 && (p.g - 0.5).abs() < 0.02, "half red over white: {p:?}");
    assert_eq!(doc.undo_description(), Some("Group opacity"), "slider drags are one step");

    // Hiding the group hides its layers and blocks painting on them.
    doc.set_group_visible(gid, false);
    assert_eq!(doc.composite_pixel(10, 10), Some(Color::WHITE));
    assert!(!doc.can_paint_active());
    doc.undo();
    assert!(doc.can_paint_active());

    // A new layer added inside the group joins it; the top member moving up leaves it.
    doc.set_active(1);
    doc.add_layer();
    assert_eq!(doc.layers()[2].group, Some(gid));
    doc.move_active_layer(1);
    assert_eq!(doc.layers()[2].group, None, "left the group at its top edge");
    doc.undo();
    assert_eq!(doc.layers()[2].group, Some(gid));

    // Ungroup keeps the layers; undo brings the group back.
    doc.ungroup(gid);
    assert!(doc.groups().is_empty() && doc.layers().iter().all(|l| l.group.is_none()));
    doc.undo();
    assert_eq!(doc.layers()[0].group, Some(gid));

    // Saved and loaded.
    let mut bytes = std::io::Cursor::new(Vec::new());
    doc.save(&mut bytes).unwrap();
    let loaded = Document::load(std::io::Cursor::new(bytes.into_inner())).unwrap();
    assert_eq!(loaded.groups(), doc.groups());
    assert_eq!(loaded.layers()[1].group, Some(gid));
    assert_eq!(loaded.composite_pixel(10, 10), doc.composite_pixel(10, 10));
}

#[test]
fn blend_modes_combine_layers_and_survive_undo_files_merge_and_psd() {
    let gray = Color::rgb(0.5, 0.5, 0.5);
    let mut doc = Document::new(20, 20, Color::WHITE);
    paint_dot(&mut doc, 10.0, 10.0, RED); // layer 0
    doc.add_layer();
    paint_dot(&mut doc, 10.0, 10.0, gray); // layer 1 on top
    assert_eq!(doc.composite_pixel(10, 10), Some(gray), "normal: gray covers red");
    doc.set_layer_blend(1, BlendMode::Multiply);
    let p = doc.composite_pixel(10, 10).unwrap();
    assert!((p.r - 0.5).abs() < 0.01 && p.g < 0.01, "multiply: half-dark red, {p:?}");
    assert_eq!(doc.undo_description(), Some("Blend mode"));
    doc.undo();
    assert_eq!(doc.composite_pixel(10, 10), Some(gray));
    doc.redo();

    // Saved and loaded.
    let mut bytes = std::io::Cursor::new(Vec::new());
    doc.save(&mut bytes).unwrap();
    let loaded = Document::load(std::io::Cursor::new(bytes.into_inner())).unwrap();
    assert_eq!(loaded.layers()[1].blend, BlendMode::Multiply);

    // PSD carries Photoshop's code for it.
    let mut psd = std::io::Cursor::new(Vec::new());
    doc.write_psd(&mut psd, crate::PsdOptions { include_paper: false, sixteen_bit: false }).unwrap();
    assert!(psd.get_ref().windows(8).any(|w| w == b"8BIMmul "), "PSD blend key");

    // Merging down bakes the multiply in.
    assert!(doc.merge_down());
    let merged = doc.composite_pixel(10, 10).unwrap();
    assert!((merged.r - 0.5).abs() < 0.01 && merged.g < 0.01, "{merged:?}");
}

#[test]
fn painting_stays_inside_the_selection() {
    let mut doc = Document::new(40, 20, Color::WHITE);
    doc.select(&SelectShape::Rect { x0: 0.0, y0: 0.0, x1: 20.0, y1: 20.0 }, SelectMode::Replace);
    assert_eq!(doc.selection_bounds(), Some(Region::new(0, 0, 20, 20)));
    // A stroke across the whole width only paints the left half.
    let brush = Brush { radius: 5.0, color: RED, ..Brush::default() };
    doc.begin_stroke();
    let mut stroke = Stroke::begin(doc.active_canvas(), &brush, DabMode::Paint, 2.0, 10.0);
    stroke.line_to(doc.active_canvas(), &brush, 38.0, 10.0);
    doc.end_stroke();
    assert_eq!(doc.composite_pixel(10, 10), Some(RED));
    assert_eq!(doc.composite_pixel(30, 10), Some(Color::WHITE), "outside the selection: untouched");

    // Fill and clear work on the selection only.
    doc.invert_selection();
    assert!(doc.fill_selection(Color::BLACK));
    assert_eq!(doc.composite_pixel(30, 10), Some(Color::BLACK));
    assert_eq!(doc.composite_pixel(10, 10), Some(RED));
    assert_eq!(doc.undo_description(), Some("Fill selection"));
    doc.undo();
    assert_eq!(doc.composite_pixel(30, 10), Some(Color::WHITE));

    // Selection changes are undoable; without a selection, tools work everywhere.
    doc.undo(); // the invert
    assert_eq!(doc.selection_bounds(), Some(Region::new(0, 0, 20, 20)));
    doc.deselect();
    assert!(doc.selection().is_none());
    assert!(!doc.clear_selected(), "nothing to clear without a selection");
    doc.select(&SelectShape::Rect { x0: 5.0, y0: 5.0, x1: 15.0, y1: 15.0 }, SelectMode::Replace);
    assert!(doc.clear_selected());
    assert_eq!(doc.composite_pixel(10, 10), Some(Color::WHITE), "cleared");
    assert_eq!(doc.composite_pixel(2, 10), Some(RED), "outside kept");
}

#[test]
fn layer_masks_hide_without_erasing() {
    let mut doc = Document::new(40, 20, Color::WHITE);
    let wide = Brush { radius: 30.0, color: RED, ..Brush::default() };
    doc.begin_stroke();
    let _ = Stroke::begin(doc.active_canvas(), &wide, DabMode::Paint, 20.0, 10.0);
    doc.end_stroke();
    assert_eq!(doc.composite_pixel(30, 10), Some(RED));

    // A mask from a selection: only the left half shows.
    doc.select(&SelectShape::Rect { x0: 0.0, y0: 0.0, x1: 20.0, y1: 20.0 }, SelectMode::Replace);
    assert!(doc.add_mask());
    doc.deselect();
    assert_eq!(doc.composite_pixel(10, 10), Some(RED));
    assert_eq!(doc.composite_pixel(30, 10), Some(Color::WHITE), "hidden, not erased");
    assert!(doc.layers()[0].canvas.pixel(30, 10).unwrap().a > 0.99, "the paint is still there");

    // Turning the mask off shows everything; undo turns it back on.
    doc.set_mask_enabled(false);
    assert_eq!(doc.composite_pixel(30, 10), Some(RED));
    doc.undo();
    assert_eq!(doc.composite_pixel(30, 10), Some(Color::WHITE));

    // Painting white on the mask reveals; one undo step.
    let reveal = Brush { radius: 4.0, hardness: 1.0, ..Brush::default() };
    assert!(doc.begin_mask_stroke());
    doc.mask_line((28.0, 10.0), (32.0, 10.0), &reveal, 1.0);
    doc.end_mask_stroke();
    assert_eq!(doc.composite_pixel(30, 10), Some(RED), "revealed");
    assert_eq!(doc.undo_description(), Some("Paint on mask"));
    doc.undo();
    assert_eq!(doc.composite_pixel(30, 10), Some(Color::WHITE));

    // Saved and loaded with the mask.
    let mut bytes = std::io::Cursor::new(Vec::new());
    doc.save(&mut bytes).unwrap();
    let loaded = Document::load(std::io::Cursor::new(bytes.into_inner())).unwrap();
    assert_eq!(loaded.layers()[0].mask, doc.layers()[0].mask);

    // Exported layer pixels have the mask applied (PSD looks the same).
    assert_eq!(doc.layer_rgba_f32(0)[10 * 40 + 30][3], 0.0);

    // Apply: the hidden paint is erased and the mask goes away; undo restores both.
    doc.apply_mask();
    assert!(doc.layers()[0].mask.is_none());
    assert_eq!(doc.layers()[0].canvas.pixel(30, 10).unwrap().a, 0.0);
    doc.undo();
    assert!(doc.layers()[0].mask.is_some());
    assert!(doc.layers()[0].canvas.pixel(30, 10).unwrap().a > 0.99);

    // Merge down bakes the mask in.
    doc.add_layer();
    doc.layers.swap(0, 1); // (put the masked layer on top for this test)
    doc.set_active(1);
    assert!(doc.merge_down());
    assert!(doc.layers()[0].mask.is_none());
    assert_eq!(doc.composite_pixel(30, 10), Some(Color::WHITE));
    assert_eq!(doc.composite_pixel(10, 10), Some(RED));
}

#[test]
fn copy_paste_and_moving_just_the_selection() {
    let mut doc = Document::new(60, 20, Color::WHITE);
    paint_dot(&mut doc, 10.0, 10.0, RED);
    paint_dot(&mut doc, 40.0, 10.0, Color::BLACK);
    doc.select(&SelectShape::Rect { x0: 0.0, y0: 0.0, x1: 25.0, y1: 20.0 }, SelectMode::Replace);

    // Copy the red dot (only) and paste it on a new layer, same place.
    let clip = doc.copy_selected().unwrap();
    assert_eq!((clip.x, clip.w), (0, 25));
    doc.paste(&clip);
    assert_eq!(doc.layers().len(), 2);
    assert_eq!(doc.layers()[1].name, "Pasted");
    assert_eq!(doc.layers()[1].canvas.pixel(10, 10), Some(RED));
    assert_eq!(doc.layers()[1].canvas.pixel(40, 10).unwrap().a, 0.0, "the black dot wasn't selected");
    assert_eq!(doc.undo_description(), Some("Paste"));
    doc.undo();

    // Transform with a selection moves only the selected paint, and the selection with it.
    let bounds = doc.begin_transform().unwrap();
    assert_eq!(bounds, Region::new(0, 0, 25, 20), "the handles frame the selection");
    doc.preview_transform(&Transform { dx: 20.0, ..Transform::default() });
    assert!(doc.apply_transform());
    assert_eq!(doc.composite_pixel(30, 10), Some(RED), "moved");
    assert_eq!(doc.composite_pixel(10, 10), Some(Color::WHITE), "left nothing behind");
    assert_eq!(doc.composite_pixel(40, 10), Some(Color::BLACK), "the rest stayed");
    assert_eq!(doc.selection_bounds(), Some(Region::new(20, 0, 45, 20)), "the selection moved too");
    doc.undo();
    assert_eq!(doc.composite_pixel(10, 10), Some(RED));
    assert_eq!(doc.selection_bounds(), Some(Region::new(0, 0, 25, 20)));

    // Cut: copied and erased.
    let cut = doc.cut_selected().unwrap();
    assert_eq!(doc.composite_pixel(10, 10), Some(Color::WHITE));
    assert!(cut.rgba8().as_chunks::<4>().0.iter().any(|p| p == &[255, 0, 0, 255]), "the clipboard image has the red");

    // An image from the system clipboard is centered on the current layer.
    assert!(doc.begin_paste_image(3, 1, &[0, 0, 255, 255, 0, 0, 255, 255]).is_err(), "wrong size: refused");
    assert!(doc.begin_paste_image(2, 1, &[0, 0, 255, 255, 0, 0, 255, 255]).is_ok());
    assert!(doc.apply_transform());
    assert_eq!(doc.layers().len(), 1);
    assert_eq!(doc.layers()[0].canvas.pixel(29, 9), Some(Color::rgb(0.0, 0.0, 1.0)));
}

#[test]
fn paste_floats_over_the_current_layer_until_placed() {
    let mut doc = Document::new(60, 20, Color::WHITE);
    paint_dot(&mut doc, 10.0, 10.0, RED);
    doc.select(&SelectShape::Rect { x0: 0.0, y0: 0.0, x1: 25.0, y1: 20.0 }, SelectMode::Replace);
    let clip = doc.copy_selected().unwrap();
    // Paste onto another layer, which has a dot of its own.
    doc.add_layer();
    paint_dot(&mut doc, 10.0, 10.0, Color::BLACK);
    let state = doc.state_id();

    // Cancel: nothing happened, and the selection is back.
    doc.begin_paste(&clip).unwrap();
    assert_eq!(doc.layers()[1].canvas.pixel(10, 10), Some(RED), "shown right away");
    assert!(doc.selection().is_none());
    doc.undo();
    assert_eq!(doc.layers()[1].canvas.pixel(10, 10), Some(Color::BLACK));
    assert_eq!(doc.selection_bounds(), Some(Region::new(0, 0, 25, 20)));
    assert_eq!(doc.state_id(), state);

    // Move it and place it: same layer, what was under it is untouched.
    doc.begin_paste(&clip).unwrap();
    doc.preview_transform(&Transform { dx: 30.0, ..Transform::default() });
    assert!(doc.apply_transform());
    assert_eq!((doc.layers().len(), doc.active_index()), (2, 1));
    assert_eq!(doc.layers()[1].canvas.pixel(40, 10), Some(RED), "moved");
    assert_eq!(doc.layers()[1].canvas.pixel(10, 10), Some(Color::BLACK), "the layer's own paint stayed");
    assert_eq!(doc.undo_description(), Some("Paste"));
    // One undo step for the paint and the selection.
    doc.undo();
    assert_eq!(doc.state_id(), state);
    assert_eq!(doc.layers()[1].canvas.pixel(40, 10).unwrap().a, 0.0);
    assert!(doc.selection().is_some());
    doc.redo();
    assert_eq!(doc.layers()[1].canvas.pixel(40, 10), Some(RED));
    assert!(doc.selection().is_none());

    // Placed without moving it still pastes.
    doc.begin_paste(&clip).unwrap();
    assert!(doc.apply_transform());
    assert_eq!(doc.layers()[1].canvas.pixel(10, 10), Some(RED));

    doc.set_lock_transparency(1, true);
    assert!(doc.begin_paste(&clip).is_err());
}

#[test]
fn a_small_paste_keeps_only_its_own_part_for_undo() {
    // Whole-layer undo steps would be about 380 MB each here: the third one
    // used to push everything older out of the history.
    let mut doc = Document::new(2480, 3508, Color::WHITE);
    doc.rename_layer(0, "First".into());
    let red = [255u8, 0, 0, 255].repeat(100);
    for i in 0..4 {
        doc.begin_paste_image(10, 10, &red).unwrap();
        doc.preview_transform(&Transform { dx: i as f32 * 100.0, ..Transform::default() });
        assert!(doc.apply_transform());
    }
    let at = |doc: &Document, i: usize| doc.layers()[0].canvas.pixel(1240 + i * 100, 1754).unwrap().a;
    for i in (0..4).rev() {
        assert_eq!((at(&doc, i), doc.undo_description()), (1.0, Some("Paste")));
        doc.undo();
        assert_eq!(at(&doc, i), 0.0);
    }
    assert_eq!(doc.undo_description(), Some("Rename layer"), "older steps are still there");
    doc.redo();
    assert_eq!(at(&doc, 0), 1.0);
}

#[test]
fn a_paste_placed_off_the_canvas_changes_no_paint() {
    let mut doc = Document::new(60, 20, Color::WHITE);
    let red = [255u8, 0, 0, 255].repeat(4);
    let off = Transform { dx: 500.0, ..Transform::default() };
    let state = doc.state_id();
    doc.begin_paste_image(2, 2, &red).unwrap();
    doc.preview_transform(&off);
    assert!(!doc.apply_transform());
    assert_eq!(doc.state_id(), state, "nothing to undo");
    // It still drops the selection, which undo brings back.
    doc.select(&SelectShape::Rect { x0: 0.0, y0: 0.0, x1: 9.0, y1: 9.0 }, SelectMode::Replace);
    doc.begin_paste_image(2, 2, &red).unwrap();
    doc.preview_transform(&off);
    assert!(doc.apply_transform());
    assert!(doc.selection().is_none());
    doc.undo();
    assert!(doc.selection().is_some());
}

/// Previews only redraw the part that changed, so many small steps (off the
/// canvas and back, rotated, at rest) must end up exactly like one big one.
#[test]
fn dragging_in_steps_looks_the_same_as_one_step() {
    let t = |dx: f32, dy: f32, sx: f32, rotation: f32| Transform { dx, dy, sx, rotation, ..Transform::default() };
    let steps =
        [t(5.0, 0.0, 1.0, 0.0), t(200.0, 0.0, 1.0, 0.0), t(-300.0, 9.0, 1.0, 0.0), t(3.0, 4.0, -1.5, 40.0), Transform::default(), t(12.0, 6.0, 0.4, 70.0)];
    for case in ["whole layer", "selection", "paste"] {
        let start = || {
            let mut doc = Document::new(80, 50, Color::WHITE);
            let brush = Brush { radius: 7.0, impasto: 1.0, loading: 1.0, wet_medium: true, color: RED, ..Brush::default() };
            doc.begin_stroke();
            let mut stroke = Stroke::begin(doc.active_canvas(), &brush, DabMode::Paint, 20.0, 20.0);
            stroke.line_to(doc.active_canvas(), &brush, 45.0, 30.0);
            doc.end_stroke();
            paint_dot(&mut doc, 30.0, 22.0, Color::BLACK);
            if case != "whole layer" {
                doc.select(&SelectShape::Ellipse { x0: 12.0, y0: 10.0, x1: 40.0, y1: 35.0 }, SelectMode::Replace);
            }
            if case == "paste" {
                let clip = doc.copy_selected().unwrap();
                doc.begin_paste(&clip).unwrap();
            } else {
                doc.begin_transform().unwrap();
            }
            doc
        };
        let mut dragged = start();
        dragged.take_dirty();
        let mut screen = dragged.composite_rgba8(dragged.bounds());
        for (i, step) in steps.iter().enumerate() {
            dragged.preview_transform(step);
            // Redraw only what it says changed, like the app does.
            if let Some(r) = dragged.take_dirty() {
                let part = dragged.composite_rgba8(r);
                for y in 0..r.height() {
                    let to = ((r.y0 + y) * 80 + r.x0) * 4;
                    screen[to..to + r.width() * 4].copy_from_slice(&part[y * r.width() * 4..(y + 1) * r.width() * 4]);
                }
            }
            let mut direct = start();
            direct.preview_transform(step);
            let (a, b) = (dragged.layers()[0].canvas.buffers(), direct.layers()[0].canvas.buffers());
            assert!(a.dry == b.dry && a.wet == b.wet, "{case}, step {i}: paint");
            assert!(a.relief == b.relief && a.wet_relief == b.wet_relief && a.water == b.water, "{case}, step {i}: thickness, water");
            assert!(screen == direct.composite_rgba8(direct.bounds()), "{case}, step {i}: on screen");
        }
        let before = start().layers()[0].canvas.buffers();
        dragged.cancel_transform();
        if case != "paste" {
            assert!(dragged.layers()[0].canvas.buffers().dry == before.dry, "{case}: cancel puts it back");
        }
    }
}

#[test]
fn dry_paint_pasted_over_wet_paint_covers_it() {
    let mut doc = Document::new(60, 20, Color::WHITE);
    let n = 60 * 20;
    doc.layers[0].canvas.set_pixels(vec![[0.0; 4]; n], Some(vec![[0.0, 0.0, 0.0, 1.0]; n]));
    doc.begin_paste_image(2, 1, &[255, 0, 0, 255, 255, 0, 0, 255]).unwrap();
    assert!(doc.apply_transform());
    assert_eq!(doc.layers()[0].canvas.pixel(29, 9), Some(RED));
    assert_eq!(doc.layers()[0].canvas.pixel(5, 5), Some(Color::BLACK));
    assert!(doc.layers()[0].canvas.has_wet_paint(), "the rest stays wet");
}

#[test]
fn groups_pass_blend_modes_through_at_any_opacity() {
    let gray = Color::rgb(0.5, 0.5, 0.5);
    let mut doc = Document::new(20, 20, Color::WHITE);
    doc.add_layer();
    paint_dot(&mut doc, 10.0, 10.0, gray);
    doc.set_layer_blend(1, BlendMode::Multiply);
    let gid = doc.group_active_layer().unwrap();
    // Gray multiplied onto white paper: gray, at 100% and (almost) at 99%.
    assert_eq!(doc.composite_pixel(10, 10), Some(gray));
    doc.set_group_opacity(gid, 0.99);
    let p = doc.composite_pixel(10, 10).unwrap();
    assert!((p.r - 0.505).abs() < 0.002 && (p.g - 0.505).abs() < 0.002, "no jump at 99%: {p:?}");
    // Over red paint below the group, the multiply still darkens it when faded.
    doc.set_active(0);
    paint_dot(&mut doc, 10.0, 10.0, RED);
    doc.set_group_opacity(gid, 0.5);
    let p = doc.composite_pixel(10, 10).unwrap();
    assert!((p.r - 0.75).abs() < 0.02 && p.g < 0.02, "half of a multiply on red: {p:?}");
}

#[test]
fn merge_down_says_when_a_blend_mode_cant_survive() {
    let gray = Color::rgb(0.5, 0.5, 0.5);
    let wide = Brush { radius: 30.0, color: RED, ..Brush::default() };
    let mut doc = Document::new(20, 20, Color::WHITE);
    doc.add_layer();
    paint_dot(&mut doc, 10.0, 10.0, gray);
    assert!(!doc.merge_down_changes_look(), "Normal merges exactly");
    doc.set_layer_blend(1, BlendMode::Multiply);
    assert!(doc.merge_down_changes_look(), "multiply over an empty layer");
    // With the layer below fully painted, the merge looks the same.
    doc.set_active(0);
    doc.begin_stroke();
    let _ = Stroke::begin(doc.active_canvas(), &wide, DabMode::Paint, 10.0, 10.0);
    doc.end_stroke();
    doc.set_active(1);
    assert!(!doc.merge_down_changes_look());
}

#[test]
fn fill_and_clear_respect_lock_transparency() {
    let mut doc = Document::new(40, 20, Color::WHITE);
    paint_dot(&mut doc, 10.0, 10.0, RED);
    doc.set_lock_transparency(0, true);
    doc.select(&SelectShape::Rect { x0: 0.0, y0: 0.0, x1: 40.0, y1: 20.0 }, SelectMode::Replace);
    assert!(!doc.clear_selected(), "nothing may be erased");
    assert!(doc.cut_selected().is_none(), "cut can't erase either");
    assert_eq!(doc.composite_pixel(10, 10), Some(RED));
    // Fill recolors the paint that's there, and nothing else.
    let alpha = |doc: &Document, x| doc.layers()[0].canvas.pixel(x, 10).unwrap().a;
    let edge = (10..40).find(|&x| alpha(&doc, x) > 0.0 && alpha(&doc, x) < 0.99).expect("a soft edge");
    let before = alpha(&doc, edge);
    assert!(doc.fill_selection(Color::BLACK));
    assert_eq!(doc.composite_pixel(10, 10), Some(Color::BLACK));
    assert_eq!(doc.composite_pixel(30, 10), Some(Color::WHITE), "empty stays empty");
    assert!((alpha(&doc, edge) - before).abs() < 1e-5, "coverage unchanged");
}

#[test]
fn selection_undo_keeps_only_the_changed_box() {
    let mut doc = Document::new(200, 100, Color::WHITE);
    doc.select(&SelectShape::Rect { x0: 10.0, y0: 10.0, x1: 20.0, y1: 20.0 }, SelectMode::Replace);
    doc.select(&SelectShape::Rect { x0: 50.0, y0: 50.0, x1: 60.0, y1: 60.0 }, SelectMode::Add);
    doc.deselect();
    let Some(Edit::Selection { region, before, after }) = doc.history.pop_undo().map(|(_, e)| e) else { panic!("a selection step") };
    assert_eq!(region, Region::new(10, 10, 60, 60), "just the box, not the canvas");
    assert_eq!(before.map(|b| b.len()), Some(50 * 50));
    assert!(after.is_none());
    let mut doc = Document::new(200, 100, Color::WHITE);
    doc.select(&SelectShape::Rect { x0: 10.0, y0: 10.0, x1: 20.0, y1: 20.0 }, SelectMode::Replace);
    doc.select(&SelectShape::Rect { x0: 50.0, y0: 50.0, x1: 60.0, y1: 60.0 }, SelectMode::Replace);
    doc.deselect();
    // Undo and redo walk back and forth exactly.
    doc.undo();
    assert_eq!(doc.selection_bounds(), Some(Region::new(50, 50, 60, 60)));
    doc.undo();
    assert_eq!(doc.selection_bounds(), Some(Region::new(10, 10, 20, 20)));
    doc.undo();
    assert!(doc.selection().is_none());
    doc.redo();
    doc.redo();
    assert_eq!(doc.selection_bounds(), Some(Region::new(50, 50, 60, 60)));
    doc.redo();
    assert!(doc.selection().is_none());
}

#[test]
fn locks_and_tracing() {
    let mut doc = Document::new(20, 20, Color::WHITE);
    paint_dot(&mut doc, 10.0, 10.0, RED);
    doc.set_locked(0, true);
    assert!(!doc.can_paint_active());
    doc.undo();
    assert!(doc.can_paint_active());

    doc.set_tracing(0, true);
    assert_eq!(doc.tracing_layer(), Some(0));
    assert!(doc.layers()[0].locked && !doc.can_paint_active(), "tracing layers are locked");
    assert_eq!(doc.tracing_color(10.0, 10.0), Some(RED));
    assert_eq!(doc.tracing_color(1.0, 1.0), None, "no paint there");
    // Only one tracing layer at a time.
    doc.add_layer();
    doc.set_tracing(1, true);
    assert_eq!(doc.tracing_layer(), Some(1));
    assert!(!doc.layers()[0].tracing);
    doc.undo();
    assert_eq!(doc.tracing_layer(), Some(0));
}

#[test]
fn state_id_tracks_unsaved_changes() {
    let mut doc = Document::new(20, 20, Color::WHITE);
    let saved = doc.state_id();
    paint_dot(&mut doc, 10.0, 10.0, Color::BLACK);
    assert_ne!(doc.state_id(), saved);
    doc.undo();
    assert_eq!(doc.state_id(), saved);
    doc.redo();
    assert_ne!(doc.state_id(), saved);
}

/// A 40x40 painting with a black square outline (x, y 10..30, 1 px thick) on layer 0.
fn outlined_square() -> Document {
    let mut doc = Document::new(40, 40, Color::WHITE);
    let line = |i: usize| {
        let (x, y) = (i % 40, i / 40);
        let on_x = (x == 10 || x == 29) && (10..30).contains(&y);
        let on_y = (y == 10 || y == 29) && (10..30).contains(&x);
        on_x || on_y
    };
    doc.active_canvas().set_pixels((0..40 * 40).map(|i| if line(i) { [0.0, 0.0, 0.0, 1.0] } else { [0.0; 4] }).collect(), None);
    doc
}

#[test]
fn fill_stays_inside_lines_on_other_layers() {
    let mut doc = outlined_square();
    doc.add_layer();
    let no_grow = FillOptions { grow: 0, ..FillOptions::default() };
    assert!(doc.fill_at(20.0, 20.0, RED, no_grow));
    let fill = |doc: &Document, x, y| doc.layers()[1].canvas.pixel(x, y).unwrap().a;
    assert_eq!(fill(&doc, 20, 20), 1.0, "inside is filled");
    assert_eq!(fill(&doc, 11, 11), 1.0, "right up to the line");
    assert_eq!(fill(&doc, 10, 20), 0.0, "not on the line");
    assert_eq!(fill(&doc, 5, 5), 0.0, "not outside");
    assert_eq!(doc.composite_pixel(10, 20), Some(Color::BLACK), "the line's layer is untouched");
    assert_eq!(doc.undo_description(), Some("Fill"));
    doc.undo();
    assert_eq!(fill(&doc, 20, 20), 0.0);

    // Grow tucks the fill under the line.
    assert!(doc.fill_at(20.0, 20.0, RED, FillOptions { grow: 1, ..FillOptions::default() }));
    assert_eq!(fill(&doc, 10, 20), 1.0, "grown under the line");
    assert_eq!(fill(&doc, 9, 20), 0.0, "but not past it");
}

#[test]
fn fill_ignores_hidden_layers_and_respects_selection() {
    let mut doc = outlined_square();
    doc.add_layer();
    // Lines on a hidden layer don't stop the fill.
    doc.toggle_visible(0);
    assert!(doc.fill_at(20.0, 20.0, RED, FillOptions::default()));
    assert_eq!(doc.layers()[1].canvas.pixel(2, 2).unwrap().a, 1.0, "fills the whole painting");
    doc.undo();
    doc.toggle_visible(0);
    // A selection limits the fill.
    doc.select(&SelectShape::Rect { x0: 0.0, y0: 0.0, x1: 20.0, y1: 40.0 }, SelectMode::Replace);
    assert!(doc.fill_at(5.0, 5.0, RED, FillOptions::default()));
    assert_eq!(doc.layers()[1].canvas.pixel(5, 35).unwrap().a, 1.0);
    assert_eq!(doc.layers()[1].canvas.pixel(35, 5).unwrap().a, 0.0, "outside the selection");
    assert!(!doc.fill_at(35.0, 5.0, RED, FillOptions::default()), "a click outside the selection fills nothing");
    assert!(!doc.fill_at(-1.0, 5.0, RED, FillOptions::default()), "nor outside the painting");
}

#[test]
fn fill_tolerance_and_wet_paint() {
    let mut doc = Document::new(20, 10, Color::WHITE);
    // Left half light grey, right half a slightly darker grey.
    doc.active_canvas().set_pixels((0..200).map(|i| if i % 20 < 10 { [0.9, 0.9, 0.9, 1.0] } else { [0.8, 0.8, 0.8, 1.0] }).collect(), None);
    doc.add_layer();
    let tight = FillOptions { tolerance: 0.05, grow: 0, ..FillOptions::default() };
    assert!(doc.fill_at(2.0, 2.0, RED, tight));
    assert_eq!(doc.layers()[1].canvas.pixel(15, 2).unwrap().a, 0.0, "a different grey stops a tight fill");
    doc.undo();
    let loose = FillOptions { tolerance: 0.2, grow: 0, wet: true, ..FillOptions::default() };
    assert!(doc.fill_at(2.0, 2.0, RED, loose));
    assert_eq!(doc.layers()[1].canvas.pixel(15, 2).unwrap().a, 1.0, "a loose fill crosses it");
    assert!(doc.layers()[1].canvas.has_wet_paint(), "wet fill is wet");
    assert_eq!(doc.layers()[1].canvas.wet_pixels()[2 * 20 + 2], [1.0, 0.0, 0.0, 1.0]);
}

#[test]
fn fill_needs_a_paintable_layer() {
    let mut doc = outlined_square();
    doc.set_locked(0, true);
    assert!(!doc.fill_at(20.0, 20.0, RED, FillOptions::default()));
}

fn watercolor_brush(color: Color, radius: f32) -> Brush {
    Brush {
        color,
        radius,
        hardness: 0.75,
        opacity: 0.5,
        wet_medium: true,
        loading: 1.0,
        oiliness: 0.15,
        flat: true,
        spacing: 0.04,
        water: 1.0,
        ..Brush::default()
    }
}

/// Paint one watercolor stroke from `a` to `b` and let it settle.
fn wash(doc: &mut Document, brush: &Brush, a: (f32, f32), b: (f32, f32), settle: crate::WaterSettle) {
    doc.begin_stroke();
    let mut stroke = Stroke::begin(doc.active_canvas(), brush, DabMode::Paint, a.0, a.1);
    stroke.line_to(doc.active_canvas(), brush, b.0, b.1);
    stroke.finish(doc.active_canvas(), brush);
    doc.settle_watercolor(settle);
    doc.end_stroke();
}

const BLUE: Color = Color::rgb(0.1, 0.2, 0.8);

#[test]
fn watercolor_wash_has_a_crisp_darker_edge() {
    let mut doc = Document::new(120, 60, Color::WHITE);
    let s = crate::WaterSettle { water: 0.3, edges: 1.0, granulation: 0.0, ..Default::default() };
    wash(&mut doc, &watercolor_brush(BLUE, 12.0), (20.0, 30.0), (100.0, 30.0), s);
    let alpha = |y: usize| doc.layers()[0].canvas.wet_pixels()[y * 120 + 60][3];
    assert_eq!(alpha(50), 0.0, "nothing beyond the wash");
    // The wash's last row, and how it compares with the middle.
    let edge = (30..60).take_while(|&y| alpha(y) > 0.02).last().expect("a wash");
    assert!(alpha(edge) > 0.15, "the wash ends in a crisp line, not a fade: {}", alpha(edge));
    assert!(alpha(edge - 1) > alpha(30), "pigment gathers at the edge: {} vs middle {}", alpha(edge - 1), alpha(30));
    assert!(doc.layers()[0].canvas.has_wet_paint(), "it's wet");
    assert_eq!(doc.undo_description(), Some("Paint"));
    doc.undo();
    assert!(!doc.layers()[0].canvas.has_wet_paint(), "stroke and settling are one undo step");
}

#[test]
fn watercolor_granulates_into_the_paper_valleys() {
    let rough = PaperSettings { kind: crate::PaperKind::Rough, depth: 1.0, ..PaperSettings::default() };
    let mut doc = Document::with_surface(160, 80, Color::WHITE, rough);
    let s = crate::WaterSettle { water: 0.2, edges: 0.0, granulation: 1.0, ..Default::default() };
    wash(&mut doc, &watercolor_brush(BLUE, 25.0), (30.0, 40.0), (130.0, 40.0), s);
    let (mut valleys, mut peaks) = (Vec::new(), Vec::new());
    for y in 30..50 {
        for x in 50..110 {
            let a = doc.layers()[0].canvas.wet_pixels()[y * 160 + x][3];
            match doc.surface().height_at(x, y) {
                h if h < 0.35 => valleys.push(a),
                h if h > 0.75 => peaks.push(a),
                _ => {}
            }
        }
    }
    let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len().max(1) as f32;
    assert!(!valleys.is_empty() && !peaks.is_empty());
    assert!(mean(&valleys) > mean(&peaks) * 1.1, "valleys {} vs peaks {}", mean(&valleys), mean(&peaks));
}

#[test]
fn watercolor_bleeds_into_wet_paint_but_not_dry() {
    let s = crate::WaterSettle { water: 0.8, edges: 0.0, granulation: 0.0, ..Default::default() };
    let red_beside_stroke = |dry_first: bool| {
        let mut doc = Document::new(140, 80, Color::WHITE);
        wash(&mut doc, &watercolor_brush(BLUE, 22.0), (20.0, 40.0), (120.0, 40.0), s);
        if dry_first {
            doc.dry_layer();
        }
        wash(&mut doc, &watercolor_brush(RED, 4.0), (40.0, 40.0), (100.0, 40.0), s);
        let c = doc.composite_pixel(70, 52).unwrap();
        c.r - c.b
    };
    let (wet, dry) = (red_beside_stroke(false), red_beside_stroke(true));
    assert!(wet > dry + 0.05, "red bleeds through the wet blue wash ({wet}) but not into dried paint ({dry})");
}

#[test]
fn watercolor_stays_inside_the_selection_and_is_deterministic() {
    let s = crate::WaterSettle { water: 1.0, edges: 0.5, granulation: 0.5, ..Default::default() };
    let paint = || {
        let mut doc = Document::new(100, 60, Color::WHITE);
        doc.select(&SelectShape::Rect { x0: 0.0, y0: 0.0, x1: 100.0, y1: 30.0 }, SelectMode::Replace);
        wash(&mut doc, &watercolor_brush(BLUE, 15.0), (10.0, 30.0), (90.0, 30.0), s);
        doc
    };
    let doc = paint();
    let wet = doc.layers()[0].canvas.wet_pixels();
    assert!(wet[20 * 100 + 50][3] > 0.1, "painted inside");
    assert!((31..60).all(|y| wet[y * 100 + 50][3] == 0.0), "nothing spreads out of the selection");
    assert_eq!(wet, paint().layers()[0].canvas.wet_pixels(), "the same stroke settles the same way");
}

#[test]
fn watercolor_glazes_over_dried_paint() {
    let mut doc = Document::new(120, 80, Color::WHITE);
    let s = crate::WaterSettle::default();
    wash(&mut doc, &watercolor_brush(Color::rgb(0.98, 0.92, 0.25), 20.0), (10.0, 40.0), (110.0, 40.0), s);
    doc.dry_layer();
    wash(&mut doc, &watercolor_brush(Color::rgb(0.16, 0.2, 0.62), 8.0), (60.0, 5.0), (60.0, 75.0), s);
    let glazed = doc.composite_pixel(60, 40).unwrap();
    let on_paper = doc.composite_pixel(60, 8).unwrap();
    // Blue laid like a film over yellow filters out the red: it turns green,
    // where blue simply covering yellow would stay a grey-violet.
    assert!(glazed.g > glazed.r + 0.03, "glaze leans green: {glazed:?}");
    assert!(glazed.r < on_paper.r - 0.1, "and is darker than the blue alone: {glazed:?} vs {on_paper:?}");
    // Dry layer keeps the look.
    doc.dry_layer();
    let dried = doc.composite_pixel(60, 40).unwrap();
    assert!((dried.r - glazed.r).abs() < 1e-4 && (dried.g - glazed.g).abs() < 1e-4, "drying doesn't change it");
}

#[test]
fn watercolor_preview_leaves_no_trace() {
    let s = crate::WaterSettle::default();
    let brush = watercolor_brush(BLUE, 10.0);
    let paint = |preview: bool| {
        let mut doc = Document::new(140, 80, Color::WHITE);
        doc.begin_stroke();
        let mut stroke = Stroke::begin(doc.active_canvas(), &brush, DabMode::Paint, 20.0, 40.0);
        for x in [50.0, 80.0, 120.0] {
            stroke.line_to(doc.active_canvas(), &brush, x, 40.0);
            if preview {
                let raw = doc.layers()[0].canvas.wet_pixels().to_vec();
                let changed = doc.layers()[0].canvas.changed_region();
                // A focused preview (around the pen) and a whole-stroke one.
                for focus in [Some(Region::new(x as usize - 20, 20, x as usize, 60)), None] {
                    let p = doc.preview_watercolor(s, focus).expect("a preview");
                    assert_ne!(doc.layers()[0].canvas.wet_pixels(), raw.as_slice(), "the preview shows the settled look");
                    doc.restore_watercolor_preview(p);
                    assert_eq!(doc.layers()[0].canvas.wet_pixels(), raw.as_slice(), "restored exactly");
                    assert_eq!(doc.layers()[0].canvas.changed_region(), changed, "previews don't grow the undo area");
                }
            }
        }
        stroke.finish(doc.active_canvas(), &brush);
        doc.settle_watercolor(s);
        doc.end_stroke();
        doc.layers()[0].canvas.wet_pixels().to_vec()
    };
    assert_eq!(paint(true), paint(false), "previewing doesn't change the result");
}

/// Settles a clear-water stroke.
const CLEAR: crate::WaterSettle = crate::WaterSettle { water: 0.5, edges: 0.5, granulation: 0.3, clear_water: true, scale: 1.0 };

fn clear_water_brush(radius: f32) -> Brush {
    Brush { loading: 0.0, paint_mode: PaintMode::Blend, ..watercolor_brush(Color::WHITE, radius) }
}

/// The paint's opacity across row `y` (wet over dry).
fn row_alpha(doc: &Document, y: usize) -> Vec<f32> {
    let w = doc.width();
    (0..w).map(|x| doc.layers()[0].canvas.combined(y * w + x)[3]).collect()
}

#[test]
fn clear_water_in_a_half_dry_wash_blooms() {
    let s = crate::WaterSettle::default();
    let mut doc = Document::new(200, 120, Color::WHITE);
    wash(&mut doc, &watercolor_brush(BLUE, 40.0), (20.0, 60.0), (180.0, 60.0), s);
    let before = row_alpha(&doc, 60);
    doc.evaporate(0.75); // half-dry
    assert!(doc.has_water());
    wash(&mut doc, &clear_water_brush(8.0), (100.0, 59.0), (100.0, 61.0), CLEAR);
    let after = row_alpha(&doc, 60);
    assert!(after[100] < before[100] - 0.1, "a pale bloom where the water landed: {} vs {}", after[100], before[100]);
    let rim = (60..140).map(|x| after[x] - before[x]).fold(f32::MIN, f32::max);
    assert!(rim > 0.1, "pigment piles up in a darker rim: +{rim}");
    assert!(after[30] == before[30] && after[170] == before[170], "far away, the wash is untouched");
}

#[test]
fn clear_water_rewets_dried_paint_without_changing_it() {
    let s = crate::WaterSettle::default();
    let mut doc = Document::new(200, 120, Color::WHITE);
    wash(&mut doc, &watercolor_brush(BLUE, 40.0), (20.0, 60.0), (180.0, 60.0), s);
    doc.dry_layer();
    assert!(!doc.has_water() && !doc.layers()[0].canvas.has_wet_paint(), "dried: no water, no wet paint");
    let before = doc.composite_pixel(100, 60).unwrap();
    wash(&mut doc, &clear_water_brush(10.0), (90.0, 60.0), (110.0, 60.0), CLEAR);
    let after = doc.composite_pixel(100, 60).unwrap();
    assert!((after.r - before.r).abs() < 0.03 && (after.b - before.b).abs() < 0.03, "the look stays: {before:?} -> {after:?}");
    assert!(doc.layers()[0].canvas.wet_pixels()[60 * 200 + 100][3] > 0.05, "some of it is wet again");
    assert!(doc.layers()[0].canvas.water()[60 * 200 + 100] > 0.5, "and the paper is wet");
}

#[test]
fn lifting_takes_more_off_wet_paint_than_dried() {
    let s = crate::WaterSettle::default();
    let lifted = |dry_first: bool| {
        let mut doc = Document::new(160, 80, Color::WHITE);
        wash(&mut doc, &watercolor_brush(BLUE, 30.0), (20.0, 40.0), (140.0, 40.0), s);
        if dry_first {
            doc.dry_layer();
        }
        let before = doc.layers()[0].canvas.combined(40 * 160 + 80)[3];
        let lift = Brush { lift: true, water: 0.25, opacity: 0.05, ..watercolor_brush(Color::WHITE, 10.0) };
        doc.begin_stroke();
        let mut stroke = Stroke::begin(doc.active_canvas(), &lift, DabMode::Erase, 70.0, 40.0);
        stroke.line_to(doc.active_canvas(), &lift, 90.0, 40.0);
        stroke.finish(doc.active_canvas(), &lift);
        doc.end_stroke();
        before - doc.layers()[0].canvas.combined(40 * 160 + 80)[3]
    };
    let (wet, dried) = (lifted(false), lifted(true));
    assert!(dried > 0.02, "dried paint lifts a little: {dried}");
    assert!(wet > dried * 1.3, "wet paint lifts more: {wet} vs {dried}");
}

#[test]
fn watercolor_dries_over_time_without_changing_its_look() {
    let s = crate::WaterSettle::default();
    let mut doc = Document::new(160, 80, Color::WHITE);
    wash(&mut doc, &watercolor_brush(BLUE, 20.0), (20.0, 40.0), (140.0, 40.0), s);
    let look = doc.composite_pixel(80, 40).unwrap();
    let water = doc.layers()[0].canvas.water()[40 * 160 + 80];
    assert!(water > 0.9, "a fresh wash is soaked: {water}");
    doc.evaporate(0.4);
    assert!((doc.layers()[0].canvas.water()[40 * 160 + 80] - (water - 0.4)).abs() < 1e-5, "drying lowers the water");
    assert!(doc.layers()[0].canvas.has_wet_paint());
    doc.evaporate(1.0);
    assert!(!doc.has_water() && !doc.layers()[0].canvas.has_wet_paint(), "dry paper: the paint dried too");
    assert_eq!(doc.composite_pixel(80, 40), Some(look), "drying doesn't change the look");
    assert_eq!(doc.undo_description(), Some("Paint"), "and isn't an undo step");
    doc.undo();
    assert!(!doc.layers()[0].canvas.has_wet_paint() && !doc.has_water(), "undo takes the stroke back");
}

#[test]
fn watercolor_doesnt_bleed_into_wet_oil_paint() {
    let s = crate::WaterSettle::default();
    let mut doc = Document::new(160, 80, Color::WHITE);
    // Wet oil paint: wet, but no water.
    let oils = Brush { color: BLUE, radius: 20.0, wet_medium: true, loading: 1.0, ..Brush::default() };
    doc.begin_stroke();
    let mut stroke = Stroke::begin(doc.active_canvas(), &oils, DabMode::Paint, 20.0, 40.0);
    stroke.line_to(doc.active_canvas(), &oils, 140.0, 40.0);
    stroke.finish(doc.active_canvas(), &oils);
    doc.end_stroke();
    assert!(doc.layers()[0].canvas.has_wet_paint() && !doc.has_water());
    let oil_spot = doc.composite_pixel(80, 52).unwrap();
    wash(&mut doc, &watercolor_brush(RED, 4.0), (40.0, 40.0), (120.0, 40.0), crate::WaterSettle { water: 1.0, ..s });
    assert_eq!(doc.composite_pixel(80, 52), Some(oil_spot), "no red bled into the oil paint");
}

#[test]
fn water_is_undone_and_saved() {
    let s = crate::WaterSettle::default();
    let mut doc = Document::new(100, 60, Color::WHITE);
    wash(&mut doc, &watercolor_brush(BLUE, 12.0), (20.0, 30.0), (80.0, 30.0), s);
    let water = doc.layers()[0].canvas.water().to_vec();
    assert!(water.iter().any(|&w| w > 0.9));
    let mut bytes = Vec::new();
    doc.save(std::io::Cursor::new(&mut bytes)).unwrap();
    let loaded = Document::load(std::io::Cursor::new(&bytes)).unwrap();
    assert_eq!(loaded.layers()[0].canvas.water(), water.as_slice(), "water saved and loaded");
    doc.undo();
    assert!(doc.layers()[0].canvas.water().iter().all(|&w| w == 0.0), "undo dries the paper again");
    doc.redo();
    assert_eq!(doc.layers()[0].canvas.water(), water.as_slice(), "redo brings the water back");
}

#[test]
fn crop_keeps_the_part_inside_and_undoes() {
    let mut doc = Document::new(20, 10, Color::WHITE);
    paint_dot(&mut doc, 12.0, 5.0, Color::BLACK);
    doc.add_layer();
    doc.take_dirty();
    let before = doc.state_id();
    assert!(doc.crop(Region::new(8, 2, 18, 9)));
    assert_eq!((doc.width(), doc.height()), (10, 7));
    assert_eq!(doc.layers().len(), 2);
    assert!(doc.layers().iter().all(|l| l.canvas.width() == 10 && l.canvas.height() == 7));
    // The dot at (12, 5) is now at (4, 3).
    assert_eq!(doc.composite_pixel(4, 3), Some(Color::BLACK));
    assert_eq!(doc.take_dirty().map(|r| (r.x1, r.y1)), Some((10, 7)), "the whole (new) canvas is redrawn");
    assert_eq!(doc.undo_description(), Some("Crop"));

    doc.undo();
    assert_eq!((doc.width(), doc.height()), (20, 10));
    assert_eq!(doc.composite_pixel(12, 5), Some(Color::BLACK));
    assert_eq!(doc.state_id(), before);
    doc.redo();
    assert_eq!((doc.width(), doc.height()), (10, 7));
    assert_eq!(doc.composite_pixel(4, 3), Some(Color::BLACK));
    // Painting still works (and undoes) at the new size.
    paint_dot(&mut doc, 1.0, 1.0, RED);
    doc.undo();
    assert_eq!((doc.width(), doc.height()), (10, 7));
}

#[test]
fn a_bigger_canvas_keeps_the_paint_and_undoes() {
    let mut doc = Document::new(20, 10, Color::WHITE);
    paint_dot(&mut doc, 12.0, 5.0, Color::BLACK);
    doc.select(&SelectShape::Rect { x0: 5.0, y0: 2.0, x1: 15.0, y1: 8.0 }, SelectMode::Replace);
    assert!(doc.add_mask());
    doc.set_lock_transparency(0, true);
    let dot = doc.layers()[0].canvas.read_region(Region::new(0, 0, 20, 10));
    let before = doc.state_id();

    assert!(!doc.resize_canvas(20, 10, (0, 0)), "already that size");
    assert!(!doc.resize_canvas(0, 10, (0, 0)), "empty");
    assert!(doc.resize_canvas(30, 24, (0, 1)), "centered across, at the bottom");
    assert_eq!((doc.width(), doc.height()), (30, 24));
    assert_eq!(doc.undo_description(), Some("Canvas size"));
    let layer = &doc.layers()[0];
    let moved = layer.canvas.read_region(Region::new(5, 14, 25, 24));
    assert_eq!((moved.dry, moved.wet, moved.relief), (dot.dry, dot.wet, dot.relief), "the paint is the same, 5 right and 14 down");
    assert_eq!(layer.canvas.pixel(2, 2).unwrap().a, 0.0, "new room is empty");
    assert!(layer.lock_transparency());
    // Mask and selection move along; the new room is unmasked and unselected.
    let (mask, sel) = (&layer.mask.as_ref().unwrap().data, doc.selection().unwrap());
    assert_eq!((mask.len(), sel.len()), (720, 720));
    assert_eq!((mask[0], sel[0]), (1.0, 0.0));
    let (inside, outside) = (18 * 30 + 15, 18 * 30 + 6);
    assert_eq!((mask[inside], sel[inside]), (1.0, 1.0));
    assert_eq!((mask[outside], sel[outside]), (0.0, 0.0));

    doc.undo();
    assert_eq!((doc.width(), doc.height()), (20, 10));
    assert_eq!(doc.state_id(), before);
    doc.redo();
    assert_eq!((doc.width(), doc.height()), (30, 24));
}

#[test]
fn canvas_size_can_grow_one_side_and_cut_the_other() {
    let mut doc = Document::new(20, 10, Color::WHITE);
    paint_dot(&mut doc, 12.0, 5.0, Color::BLACK);
    assert!(doc.resize_canvas(10, 20, (1, -1)), "keeps the right side and the top");
    assert_eq!((doc.width(), doc.height()), (10, 20));
    assert_eq!(doc.composite_pixel(2, 5), Some(Color::BLACK));
}

#[test]
fn crop_refuses_empty_or_whole_and_clamps() {
    let mut doc = Document::new(20, 10, Color::WHITE);
    assert!(!doc.crop(Region::new(5, 5, 5, 9)), "empty");
    assert!(!doc.crop(Region::new(0, 0, 20, 10)), "already the whole canvas");
    assert!(!doc.crop(Region::new(0, 0, 50, 50)), "clamped to the whole canvas");
    assert!(doc.crop(Region::new(10, 0, 50, 50)));
    assert_eq!((doc.width(), doc.height()), (10, 10));
}

#[test]
fn crop_to_selection_crops_masks_and_selection() {
    let mut doc = Document::new(20, 20, Color::WHITE);
    assert!(!doc.crop_to_selection(), "nothing selected");
    doc.select(&SelectShape::Rect { x0: 5.0, y0: 6.0, x1: 15.0, y1: 12.0 }, SelectMode::Replace);
    assert!(doc.add_mask());
    assert!(doc.crop_to_selection());
    assert_eq!((doc.width(), doc.height()), (10, 6));
    let sel = doc.selection().expect("still selected");
    assert_eq!(sel.len(), 60);
    assert!(sel.iter().all(|&v| v > 0.99), "the whole cropped canvas is selected");
    assert_eq!(doc.layers()[0].mask.as_ref().unwrap().data.len(), 60);
    doc.undo();
    assert_eq!(doc.selection().unwrap().len(), 400);
    assert_eq!(doc.layers()[0].mask.as_ref().unwrap().data.len(), 400);
}

#[test]
fn a_faint_leftover_selection_is_no_selection() {
    // Subtracting a slightly different shape leaves a faint ring along its
    // soft edge. Nothing in it is half selected, so no outline shows: it must
    // not stay around and keep the brush from painting.
    let mut doc = Document::new(60, 60, Color::WHITE);
    doc.select(&SelectShape::Ellipse { x0: 10.0, y0: 10.0, x1: 50.0, y1: 50.0 }, SelectMode::Replace);
    doc.select(&SelectShape::Ellipse { x0: 9.6, y0: 9.6, x1: 50.3, y1: 50.3 }, SelectMode::Subtract);
    assert!(doc.selection().is_none(), "the faint ring is dropped");
    let brush = Brush { radius: 4.0, color: RED, ..Brush::default() };
    doc.begin_stroke();
    let mut stroke = Stroke::begin(doc.active_canvas(), &brush, DabMode::Paint, 30.0, 30.0);
    stroke.line_to(doc.active_canvas(), &brush, 40.0, 30.0);
    doc.end_stroke();
    assert_eq!(doc.composite_pixel(35, 30), Some(RED), "painting works again");
    // Undo brings back the ellipse that was there before the subtract.
    doc.undo();
    doc.undo();
    assert_eq!(doc.selection_bounds(), Some(Region::new(10, 10, 50, 50)));
}

// ----- Import layers from another painting -----

/// A 20×20 painting: "Base" with a red dot at (5, 5), "Ink" (multiply, 50%)
/// and "Hair" both in group "Head".
fn other_painting() -> Document {
    let mut src = Document::new(20, 20, Color::WHITE);
    src.rename_layer(0, "Base".into());
    paint_dot(&mut src, 5.0, 5.0, RED);
    src.add_layer();
    src.rename_layer(1, "Ink".into());
    src.set_opacity(1, 0.5);
    src.set_layer_blend(1, BlendMode::Multiply);
    src.group_active_layer();
    src.add_layer(); // joins the group
    src.rename_layer(2, "Hair".into());
    src
}

#[test]
fn import_layers_copies_paint_and_settings_as_one_undo_step() {
    let src = other_painting();
    let mut doc = Document::new(20, 20, Color::WHITE);
    doc.add_layer();
    doc.set_active(0);
    assert_eq!(doc.import_layers(&src, &[1, 0, 1]), Ok(2), "bottom-first order, duplicates ignored");
    let names: Vec<&str> = doc.layers().iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["Layer 1", "Base", "Ink", "Layer 2"], "above the current layer, in the source's order");
    assert_eq!(doc.active_index(), 2, "the top imported layer is current");
    assert_eq!(doc.layers()[1].canvas.pixel(5, 5), src.layers()[0].canvas.pixel(5, 5), "paint copied");
    assert_eq!((doc.layers()[2].opacity, doc.layers()[2].blend), (0.5, BlendMode::Multiply));
    let ink = doc.group(doc.layers()[2].group.expect("grouped")).unwrap();
    assert_eq!(ink.name, "Group 1", "its group came along");
    assert_eq!(doc.layers()[1].group, None);

    doc.undo();
    assert_eq!(doc.layers().len(), 2, "one undo removes them all");
    assert!(doc.groups().iter().all(|g| doc.layers().iter().all(|l| l.group != Some(g.id))));
    doc.redo();
    assert_eq!(doc.layers().len(), 4);
    assert_eq!(doc.layers()[2].group.and_then(|g| doc.group(g)).map(|g| g.name.as_str()), Some("Group 1"));
}

#[test]
fn imported_groups_stay_together() {
    let src = other_painting();
    let mut doc = Document::new(20, 20, Color::WHITE);
    doc.import_layers(&src, &[1, 2]).unwrap();
    let (a, b) = (doc.layers()[1].group, doc.layers()[2].group);
    assert!(a.is_some() && a == b, "both in one new group");
    // Importing again while inside that group: the new group goes above it, not inside.
    doc.set_active(1);
    doc.import_layers(&src, &[1, 2]).unwrap();
    let groups: Vec<Option<u32>> = doc.layers().iter().map(|l| l.group).collect();
    assert_eq!(groups[1..3], [a, a], "first group untouched");
    assert!(groups[3].is_some() && groups[3] == groups[4] && groups[3] != a, "second import is its own group, above");
    // An ungrouped layer imported inside a group joins it (like a new layer).
    doc.set_active(1);
    doc.import_layers(&src, &[0]).unwrap();
    assert_eq!(doc.layers()[2].group, a);
}

#[test]
fn import_layers_from_a_different_size_centers_them() {
    let src = other_painting(); // 20×20, dot at (5, 5)
    let mut doc = Document::new(30, 10, Color::WHITE);
    doc.import_layers(&src, &[0]).unwrap();
    let layer = &doc.layers()[1];
    assert_eq!((layer.canvas.width(), layer.canvas.height()), (30, 10));
    // Offset (5, -5): source (5, 5) lands at (10, 0).
    assert_eq!(layer.canvas.pixel(10, 0), src.layers()[0].canvas.pixel(5, 5));
}

#[test]
fn only_one_tracing_layer_after_import() {
    let mut src = other_painting();
    src.set_tracing(0, true);
    let mut doc = Document::new(20, 20, Color::WHITE);
    doc.import_layers(&src, &[0]).unwrap();
    assert!(doc.layers()[1].tracing, "kept: there was none");
    doc.import_layers(&src, &[0]).unwrap();
    assert!(!doc.layers()[2].tracing && doc.layers()[2].locked, "not a second tracing layer (still locked)");
}

/// A 40×10 image: the left half red, the right half blue.
fn wide_image() -> Vec<u8> {
    (0..400).flat_map(|i| if i % 40 < 20 { [255u8, 0, 0, 255] } else { [0, 0, 255, 255] }).collect()
}

#[test]
fn an_image_bigger_than_the_canvas_can_be_scaled_to_fit_or_fill() {
    let blue = Color::rgb(0.0, 0.0, 1.0);
    let mut doc = Document::new(20, 20, Color::WHITE);
    let state = doc.state_id();
    let frame = doc.begin_import_image("Wide", 40, 10, &wide_image()).unwrap();
    assert_eq!(frame, Frame { x0: -10, y0: 5, x1: 30, y1: 15 }, "the whole image, past the edges");

    // Fit: all of it shows, both ends too.
    let fit = Transform::default().fitted(frame, 20, 20, false);
    assert_eq!((fit.sx, fit.sy), (0.5, 0.5));
    doc.preview_transform(&fit);
    let at = |doc: &Document, x, y| doc.layers()[1].canvas.pixel(x, y).unwrap();
    assert_eq!((at(&doc, 1, 10), at(&doc, 18, 10)), (RED, blue));
    assert_eq!((at(&doc, 10, 6).a, at(&doc, 10, 13).a), (0.0, 0.0), "empty above and below");
    // Fill: covers the canvas top to bottom.
    doc.preview_transform(&Transform::default().fitted(frame, 20, 20, true));
    assert_eq!((at(&doc, 5, 1), at(&doc, 15, 18)), (RED, blue));
    // Actual size, moved: what was off the canvas comes into view.
    doc.preview_transform(&Transform { dx: 10.0, ..Transform::default() });
    assert_eq!((at(&doc, 0, 10), at(&doc, 19, 10)), (RED, RED));

    // Cancel: no layer, nothing to undo.
    doc.undo();
    assert_eq!((doc.layers().len(), doc.active_index(), doc.state_id()), (1, 0, state));

    // Apply: the layer and its paint are one undo step.
    doc.begin_import_image("Wide", 40, 10, &wide_image()).unwrap();
    doc.preview_transform(&fit);
    assert!(doc.apply_transform());
    assert_eq!(doc.undo_description(), Some("Import image"));
    doc.undo();
    assert_eq!((doc.layers().len(), doc.state_id()), (1, state));
    doc.redo();
    assert_eq!((doc.layers()[1].name.as_str(), at(&doc, 1, 10), at(&doc, 18, 10)), ("Wide", RED, blue));
}

#[test]
fn a_pasted_image_bigger_than_the_canvas_keeps_all_of_it() {
    let mut doc = Document::new(20, 20, Color::WHITE);
    let frame = doc.begin_paste_image(40, 10, &wide_image()).unwrap();
    doc.preview_transform(&Transform::default().fitted(frame, 20, 20, false));
    assert!(doc.apply_transform());
    let canvas = &doc.layers()[0].canvas;
    assert_eq!((canvas.pixel(1, 10), canvas.pixel(18, 10)), (Some(RED), Some(Color::rgb(0.0, 0.0, 1.0))));
}

#[test]
fn importing_an_image_leaves_the_selection_alone() {
    let mut doc = Document::new(20, 20, Color::WHITE);
    doc.select(&SelectShape::Rect { x0: 0.0, y0: 0.0, x1: 5.0, y1: 5.0 }, SelectMode::Replace);
    doc.begin_import_image("Wide", 40, 10, &wide_image()).unwrap();
    doc.apply_transform();
    assert_eq!(doc.selection_bounds(), Some(Region::new(0, 0, 5, 5)));
    assert_eq!(doc.layers()[1].canvas.pixel(19, 10), Some(Color::rgb(0.0, 0.0, 1.0)), "all of it lands, not just the selected part");
}

#[test]
fn a_long_thin_stroke_keeps_only_what_it_touched_for_undo() {
    let mut doc = Document::new(1000, 1000, Color::WHITE);
    let brush = Brush { color: Color::BLACK, radius: 4.0, ..Brush::default() };
    let blank = doc.composite_rgba8(doc.bounds());
    doc.begin_stroke();
    let mut stroke = Stroke::begin(doc.active_canvas(), &brush, DabMode::Paint, 10.0, 10.0);
    stroke.line_to(doc.active_canvas(), &brush, 990.0, 990.0);
    stroke.finish(doc.active_canvas(), &brush);
    doc.end_stroke();
    let painted = doc.composite_rgba8(doc.bounds());
    doc.undo();
    assert_eq!(doc.composite_rgba8(doc.bounds()), blank);
    assert_eq!(doc.layers()[0].canvas.bytes(), 0, "an empty layer takes no memory");
    // (What's undone holds the line; undoing it again would only need the blank tiles.)
    let Some(Edit::Tiles { change, .. }) = doc.history.pop_redo().map(|(_, e)| e) else { panic!("a stroke step") };
    let (bytes, layer) = (change.bytes(), 1000 * 1000 * Buffers::BYTES_PER_PIXEL);
    assert!(bytes > 0 && bytes < layer / 10, "{bytes} bytes for a diagonal line on a {layer} byte layer");
    doc.flip(Edit::Tiles { layer: 0, change });
    assert_eq!(doc.composite_rgba8(doc.bounds()), painted);
}

#[test]
fn a_smaller_undo_limit_drops_the_oldest_steps() {
    let mut doc = Document::new(64, 64, Color::WHITE);
    let start = doc.state_id();
    for _ in 0..5 {
        paint_dot(&mut doc, 32.0, 32.0, RED);
    }
    // Each step keeps the paint the next dot changed.
    let step = doc.layers()[0].canvas.bytes();
    // Undone steps count too.
    doc.undo();
    doc.undo();
    doc.set_undo_limit(3 * step);
    let mut undone = 0;
    while doc.undo_description().is_some() {
        doc.undo();
        undone += 1;
    }
    assert_eq!(undone, 1);
    assert_ne!(doc.state_id(), start, "the first strokes are still there, so it isn't the blank painting");
    let mut redone = 0;
    while doc.redo_description().is_some() {
        doc.redo();
        redone += 1;
    }
    assert_eq!(redone, 3);
    // Even with no room at all, the last step can be undone.
    doc.set_undo_limit(0);
    assert!(doc.undo_description().is_some());
}

#[test]
fn layers_take_memory_only_where_theres_paint() {
    let mut doc = Document::new(640, 640, Color::WHITE);
    let used = |doc: &Document| doc.layers().iter().map(|l| l.canvas.bytes()).sum::<usize>();
    let full = 640 * 640 * Buffers::BYTES_PER_PIXEL;
    doc.add_layer();
    assert_eq!(used(&doc), 0);
    paint_dot(&mut doc, 32.0, 32.0, RED);
    let dot = used(&doc);
    assert!(dot > 0 && dot <= full / 100, "one tile at most");
    // Moved elsewhere, saved and opened again, or cleared: still only what's there.
    doc.transform_layer(Transform { dx: 192.0, dy: 128.0, ..Transform::default() }, None).unwrap();
    assert_eq!(used(&doc), dot);
    let mut file = std::io::Cursor::new(Vec::new());
    doc.save(&mut file).unwrap();
    let opened = Document::load(file).unwrap();
    assert_eq!(used(&opened), dot);
    assert_eq!(opened.composite_rgba8(opened.bounds()), doc.composite_rgba8(doc.bounds()));
    doc.clear_active_layer();
    assert_eq!(used(&doc), 0);
    doc.undo();
    assert_eq!(used(&doc), dot);
}

#[test]
fn undo_after_watercolor_dried_leaves_no_paint_behind() {
    let mut doc = Document::new(200, 200, Color::WHITE);
    let blank = doc.composite_rgba8(doc.bounds());
    let brush = Brush { color: RED, radius: 20.0, water: 1.0, ..Brush::default() };
    doc.begin_stroke();
    let style = crate::DabStyle {
        color: RED,
        opacity: 1.0,
        mode: DabMode::Paint,
        wetness: crate::Wetness::Wet,
        texture: None,
        reach: 1.0,
        pigment: None,
        relief: None,
        bands: None,
        flow: None,
    };
    doc.active_canvas().dab_with(100.0, 100.0, &brush, &style);
    doc.end_stroke();
    let wet = doc.composite_rgba8(doc.bounds());
    assert!(doc.layers()[0].canvas.has_wet_paint() && doc.layers()[0].canvas.has_water());
    // Drying moves the paint from the wet to the dry data, outside the history.
    doc.active_canvas().evaporate(2.0);
    assert!(!doc.layers()[0].canvas.has_wet_paint());
    assert_eq!(doc.composite_rgba8(doc.bounds()), wet);
    doc.undo();
    assert_eq!(doc.composite_rgba8(doc.bounds()), blank);
    assert_eq!(doc.layers()[0].canvas.bytes(), 0);
    doc.redo();
    assert_eq!(doc.composite_rgba8(doc.bounds()), wet);
}

#[test]
fn a_snapshot_keeps_the_painting_as_it_was() {
    let mut doc = Document::new(256, 256, Color::WHITE);
    let red = Brush { color: Color::rgb(0.8, 0.1, 0.1), radius: 10.0, ..Brush::default() };
    let dab = |doc: &mut Document, x: f32| {
        doc.begin_stroke();
        let mut stroke = crate::Stroke::begin(doc.active_canvas(), &red, DabMode::Paint, x, 40.0);
        stroke.finish(doc.active_canvas(), &red);
        doc.end_stroke();
    };
    dab(&mut doc, 40.0);
    doc.add_layer();
    let before = doc.composite_rgba8(doc.bounds());
    let snapshot = doc.snapshot();
    dab(&mut doc, 200.0);
    doc.delete_active_layer();
    assert!(doc.composite_rgba8(doc.bounds()) != snapshot.composite_rgba8(doc.bounds()) || doc.layers().len() != snapshot.layers().len());
    assert!(snapshot.composite_rgba8(snapshot.bounds()) == before);
    assert_eq!(snapshot.layers().len(), 2);
    assert!(snapshot.undo_description().is_none());

    // It can be saved from another thread, and opens as it was.
    let bytes = std::thread::spawn(move || {
        let mut out = std::io::Cursor::new(Vec::new());
        snapshot.save(&mut out).map(|()| out.into_inner())
    });
    let opened = Document::load(std::io::Cursor::new(bytes.join().unwrap().unwrap())).unwrap();
    assert!(opened.composite_rgba8(opened.bounds()) == before);
}
