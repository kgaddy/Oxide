//! Times one step of dragging a pasted piece over a big, thickly painted
//! canvas (what the app does each frame, except the GPU upload):
//! cargo run --release -p oxide-engine --example bench_drag
use oxide_engine::{Color, Document, PaperKind, PaperSettings, SelectMode, SelectShape, Transform};
use std::time::Instant;

fn main() {
    let surface = PaperSettings { kind: PaperKind::Canvas, depth: 0.4, ..PaperSettings::default() };
    let (w, h) = (2480, 3508);
    let mut doc = Document::with_surface(w, h, Color::rgb(0.96, 0.94, 0.89), surface);
    let paint = (0..w * h).map(|i| [(i % w) as f32 / w as f32, 0.4, 0.2, 1.0]).collect::<Vec<_>>();
    let relief = (0..w * h).map(|i| ((i % w) as f32 * 0.3).sin().abs() * 0.8).collect();
    doc.active_canvas().set_pixels(paint, None);
    doc.active_canvas().set_relief(relief, None);
    doc.add_layer();
    doc.set_active(0);
    for size in [300.0, 1000.0] {
        doc.select(&SelectShape::Rect { x0: 200.0, y0: 200.0, x1: 200.0 + size, y1: 200.0 + size }, SelectMode::Replace);
        let clip = doc.copy_selected().unwrap();
        for (what, rotation) in [("move", 0.0), ("move, rotated", 20.0)] {
            doc.begin_paste(&clip).unwrap();
            doc.preview_transform(&Transform { rotation, ..Transform::default() });
            doc.take_dirty();
            let mut times: Vec<[f64; 2]> = (1..=15)
                .map(|step| {
                    let d = step as f32 * 12.0;
                    let start = Instant::now();
                    doc.preview_transform(&Transform { dx: d, dy: d, rotation, ..Transform::default() });
                    let engine = start.elapsed().as_secs_f64() * 1000.0;
                    let dirty = doc.take_dirty().unwrap();
                    std::hint::black_box(doc.composite_rgba8(dirty));
                    [engine, start.elapsed().as_secs_f64() * 1000.0]
                })
                .collect();
            times.sort_by(|a, b| a[1].total_cmp(&b[1]));
            let [engine, total] = times[times.len() / 2];
            println!("{size} px piece, {what}: {total:.1} ms a step ({engine:.1} ms moving the paint, the rest drawing)");
            doc.cancel_transform();
        }
    }
}
