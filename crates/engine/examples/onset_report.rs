//! The start of generated clips (hypothesis d of the OmniVoice start noise,
//! 2026-11-26): for each WAV given, the first sample, the level of its
//! first 50 / 150 / 300 ms relative to its loud frames, and when the speech
//! level is first reached. Read-only; no model.
//!
//! ```sh
//! cargo run -p cs-engine --example onset_report -- a.wav b.wav …
//! ```

use cs_engine::reference_edges::{FRAME_SECS, frame_db};

fn main() {
    println!(
        "clip | first sample | 0-50 ms | 0-150 ms | 0-300 ms | onset (> -20 dB) | first quiet gap"
    );
    for p in std::env::args().skip(1) {
        let r = hound::WavReader::open(&p).expect("wav");
        let rate = r.spec().sample_rate;
        let s: Vec<f32> = r
            .into_samples::<i16>()
            .map(|x| x.unwrap_or(0) as f32 / 32768.0)
            .collect();
        let db = frame_db(&s, rate);
        let mean = |ms: f64| {
            let n = ((ms / 1000.0) / FRAME_SECS) as usize;
            let v: Vec<f32> = db.iter().take(n).copied().collect();
            // Energy mean, in dB.
            10.0 * (v.iter().map(|d| 10f32.powf(d / 10.0)).sum::<f32>() / v.len().max(1) as f32)
                .log10()
        };
        let onset = db
            .iter()
            .position(|d| *d > -20.0)
            .map(|i| i as f64 * FRAME_SECS);
        // A quiet gap (< -35 dB, 60 ms) after an early burst: junk, then the word.
        let mut gap = None;
        let mut run = 0;
        for (i, d) in db.iter().enumerate().take((0.6 / FRAME_SECS) as usize) {
            if *d < -35.0 {
                run += 1;
                if run >= 3 && db[..i].iter().any(|x| *x > -25.0) {
                    gap = Some(i as f64 * FRAME_SECS);
                    break;
                }
            } else {
                run = 0;
            }
        }
        let name = std::path::Path::new(&p)
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_string();
        println!(
            "{name} | {:+.4} | {:.1} dB | {:.1} dB | {:.1} dB | {} | {}",
            s.first().copied().unwrap_or(0.0),
            mean(50.0),
            mean(150.0),
            mean(300.0),
            onset.map_or("-".into(), |o| format!("{o:.2} s")),
            gap.map_or("none".into(), |g| format!("at {g:.2} s")),
        );
    }
}
