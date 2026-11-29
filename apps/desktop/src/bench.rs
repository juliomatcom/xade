//! Frame-cost measurement for the ignored benches. Run on an optimized build:
//! `CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true cargo test --release -p xade --lib bench_ --
//! --ignored --nocapture --test-threads 1`.

const FRAMES: u32 = 120;
/// Frames dropped before timing, so first-frame layout and caches settle.
const WARMUP: u32 = 20;

/// Draws `draw` for `FRAMES` headless frames of `size` and prints the mean and p95 CPU time of
/// the timed ones.
pub fn frames(label: &str, size: egui::Vec2, mut draw: impl FnMut(&mut egui::Ui)) {
    let ctx = egui::Context::default();
    crate::theme::apply(&ctx);
    let mut times = Vec::new();
    for frame in 0..FRAMES {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            time: Some(f64::from(frame) / 60.0),
            ..Default::default()
        };
        let start = std::time::Instant::now();
        ctx.run_ui(input, &mut draw).drop_without_applying_deltas();
        if frame >= WARMUP {
            times.push(start.elapsed().as_secs_f64() * 1000.0);
        }
    }
    times.sort_by(f64::total_cmp);
    let mean = times.iter().sum::<f64>() / times.len() as f64;
    let p95 = times[times.len() * 95 / 100];
    println!("bench {label}: mean {mean:.2} ms, p95 {p95:.2} ms per frame");
}

/// An assistant reply with prose, a list, a fenced code block and a table.
pub fn reply(i: usize) -> String {
    format!(
        "Answer {i} with **bold** text and a list:\n\n- one\n- two\n\n```rust\nfn main() {{\n    \
         let x = {i};\n    println!(\"{{x}}\");\n}}\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n"
    )
}
