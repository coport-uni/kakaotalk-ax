//! One-off offline diagnostic for coport-uni/kakaotalk-ax#4.
//!
//! Loads a raw 32-bit BGRA capture of a chat history (as written by
//! `System.Drawing` `LockBits` with `Format32bppArgb`), runs the library's
//! `photo_boxes` on it, and repeats the same tracking with a trace: every
//! track it finishes, which filter drops it, and the runs of selected rows.
//! It sends no input and needs no KakaoTalk window. With `ocr` as the
//! fifth argument it instead prints the WinRT OCR lines of the capture
//! enlarged by `TIME_LABEL_OCR_SCALE`, to see how the time labels read.
//!
//! Usage: `diag_photo_boxes <capture.bgra> <width> <height> <dpi> [y_from y_to | ocr]`.
//! Lifetime: until #4 is closed.

use kakaotalk_ax::win32_api::OcrBackend;
use kakaotalk_ax::win32_attachment::photo_boxes;
use kakaotalk_ax::win32_image::Frame;
use kakaotalk_ax::win32_ocr::WinRtOcr;

/// Enlargement before OCR, as the self-chat menu check in `win32_engine` uses.
const OCR_SCALE: usize = 2;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 5 {
        eprintln!("usage: diag_photo_boxes <capture.bgra> <width> <height> <dpi> [y_from y_to]");
        std::process::exit(2);
    }
    let data = std::fs::read(&args[1]).expect("read capture");
    let width: usize = args[2].parse().unwrap();
    let height: usize = args[3].parse().unwrap();
    let dpi: u32 = args[4].parse().unwrap();
    let trace_rows = if args.len() >= 7 {
        Some((
            args[5].parse::<usize>().unwrap(),
            args[6].parse::<usize>().unwrap(),
        ))
    } else {
        None
    };
    assert_eq!(data.len(), width * height * 4, "capture size");
    let frame = Frame::new(width, height, data);
    if args.get(5).map(String::as_str) == Some("ocr") {
        let lines = WinRtOcr::new()
            .recognize("ko", &frame.scale(OCR_SCALE))
            .expect("ocr");
        for l in lines {
            let s = OCR_SCALE as f64;
            println!(
                "ocr y {:.0}..{:.0} x {:.0}..{:.0} {:?}",
                l.y / s,
                (l.y + l.height) / s,
                l.x / s,
                (l.x + l.width) / s,
                l.text
            );
        }
        return;
    }

    let boxes = photo_boxes(&frame, dpi);
    println!("library photo_boxes: {}", boxes.len());
    for b in &boxes {
        println!("  box {:?} size {}x{}", b, b.2 - b.0, b.3 - b.1);
    }
    trace(&frame, dpi, trace_rows);
}

/// Repeats `photo_boxes` step by step and prints why each track survives
/// or is dropped. Keep in step with `src/win32_attachment.rs`.
fn trace(frame: &Frame, dpi: u32, rows: Option<(usize, usize)>) {
    let scale = dpi as f64 / 96.0;
    let minimum = (54.0 * scale).round() as usize;
    let tolerance = (7.0 * scale).round() as usize;
    let gap = ((3.0 * scale).round() as usize).max(2);
    let left = (9.0 * scale).round() as usize;
    let right = frame.width.saturating_sub((22.0 * scale).round() as usize);
    println!("params: minimum {minimum} tolerance {tolerance} gap {gap} left {left} right {right}");

    let mut tracks: Vec<[usize; 5]> = Vec::new();
    let mut finished: Vec<[usize; 5]> = Vec::new();
    for y in 1..frame.height.saturating_sub(1) {
        let (b, g, r) = frame.pixel(3, y);
        let mut runs: Vec<(usize, usize)> = Vec::new();
        let mut all_runs: Vec<(usize, usize)> = Vec::new();
        let mut start: Option<usize> = None;
        let mut last: Option<usize> = None;
        for x in left..right {
            let (bb, gg, rr) = frame.pixel(x, y);
            let diff = (b as i32 - bb as i32)
                .abs()
                .max((g as i32 - gg as i32).abs())
                .max((r as i32 - rr as i32).abs());
            if diff >= 25 {
                if last.is_none() || x - last.unwrap() > gap {
                    if let (Some(s), Some(l)) = (start, last) {
                        all_runs.push((s, l + 1));
                        if l + 1 - s >= minimum {
                            runs.push((s, l + 1));
                        }
                    }
                    start = Some(x);
                }
                last = Some(x);
            }
        }
        if let (Some(s), Some(l)) = (start, last) {
            all_runs.push((s, l + 1));
            if l + 1 - s >= minimum {
                runs.push((s, l + 1));
            }
        }
        if let Some((from, to)) = rows {
            if (from..to).contains(&y) {
                let wide: Vec<_> = all_runs.iter().filter(|r| r.1 - r.0 >= 10).collect();
                println!("  y {y} bg ({r},{g},{b}) runs {runs:?} wide-ish {wide:?}");
            }
        }
        for (r_start, r_end) in runs {
            let existing = tracks.iter_mut().find(|t| {
                y.saturating_sub(t[3]) <= tolerance
                    && t[0].abs_diff(r_start) <= tolerance
                    && t[2].abs_diff(r_end) <= tolerance
            });
            if let Some(t) = existing {
                t[0] = t[0].min(r_start);
                t[2] = t[2].max(r_end);
                t[3] = y + 1;
                t[4] += 1;
            } else {
                tracks.push([r_start, y, r_end, y + 1, 1]);
            }
        }
        let mut remaining = Vec::with_capacity(tracks.len());
        for t in tracks {
            if y.saturating_sub(t[3]) > tolerance {
                finished.push(t);
            } else {
                remaining.push(t);
            }
        }
        tracks = remaining;
    }
    finished.extend(tracks);

    let min_height = (40.0 * scale).round() as usize;
    println!("all tracks: {}", finished.len());
    for t in &finished {
        let h = t[3].saturating_sub(t[1]);
        let coverage = t[4] as f64 / h.max(1) as f64;
        let mut why = Vec::new();
        if h < min_height {
            why.push("short");
        }
        if coverage < 0.76 {
            why.push("coverage");
        }
        if t[1] <= 2 {
            why.push("top_edge");
        }
        if t[3] >= frame.height.saturating_sub(2) {
            why.push("bottom_edge");
        }
        if h >= 10 {
            println!(
                "  track x {}..{} y {}..{} ({}x{}) hit {} coverage {:.2} {}",
                t[0],
                t[2],
                t[1],
                t[3],
                t[2] - t[0],
                h,
                t[4],
                coverage,
                if why.is_empty() {
                    "KEPT".to_string()
                } else {
                    why.join(",")
                }
            );
        }
    }
}
