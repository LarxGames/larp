//! Larxing's launch screen: when the title starts (`series-s` or `series-x`)
//! a full-screen picture with the Larxing logo and a progress bar shows over
//! the frame while the pipelines are made; when the hold ends the picture is
//! taken away and the settings menu is asked to open once ([`take_ready`]).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

static LOGO_PNG: &[u8] = include_bytes!("../../assets/larxing_logo.png");

/// Set when loading has ended; taken once by the settings menu.
static READY: AtomicBool = AtomicBool::new(false);
static STARTED: AtomicBool = AtomicBool::new(false);

/// The decoded logo: width, height, straight RGBA.
fn logo() -> Option<&'static (u32, u32, Vec<u8>)> {
    static LOGO: OnceLock<Option<(u32, u32, Vec<u8>)>> = OnceLock::new();
    LOGO.get_or_init(|| {
        let mut reader = png::Decoder::new(std::io::Cursor::new(LOGO_PNG)).read_info().ok()?;
        let mut buf = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut buf).ok()?;
        if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
            return None;
        }
        buf.truncate(info.buffer_size());
        Some((info.width, info.height, buf))
    })
    .as_ref()
}

/// Whether loading ended since the last call (true once).
pub fn take_ready() -> bool {
    READY.swap(false, Ordering::AcqRel)
}

/// Shows the launch screen and watches the pipelines until the title's menu
/// is let through. Called once, after the console is chosen.
pub fn start() {
    if STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    super::show_painted(painter(0.0));
    let spawned = std::thread::Builder::new().name("larp-splash".into()).spawn(|| {
        let began = Instant::now();
        let mut seen_hold = false;
        let mut last = 0u32;
        loop {
            std::thread::sleep(Duration::from_millis(250));
            let (hold, made, of) = crate::pipeline::loading_state();
            seen_hold |= hold;
            // Without a hold that ever began, do not keep the title covered.
            let gave_up = !seen_hold && began.elapsed() > Duration::from_secs(180);
            if (seen_hold && !hold) || gave_up || began.elapsed() > Duration::from_secs(3 * 3600) {
                break;
            }
            let fraction = if of == 0 { 0.0 } else { (made as f32 / of as f32).clamp(0.0, 1.0) };
            let step = (fraction * 200.0) as u32;
            if step != last {
                last = step;
                super::show_painted(painter(fraction));
            }
        }
        super::hide();
        READY.store(true, Ordering::Release);
    });
    if spawned.is_err() {
        super::hide();
    }
}

fn painter(fraction: f32) -> super::Painter {
    Arc::new(move |w, h| paint(w, h, fraction))
}

/// The picture for an output `w` x `h`: a dark red-black ground, the logo in
/// the middle, a bar under it filled to `fraction`.
fn paint(w: u32, h: u32, fraction: f32) -> Option<(u32, u32, Vec<[u8; 4]>)> {
    if w < 64 || h < 64 {
        return None;
    }
    let (lw, lh, rgba) = logo()?;
    let mut px = Vec::with_capacity(w as usize * h as usize);
    for y in 0..h {
        let t = y as f32 / h as f32;
        let row = [(10.0 + 18.0 * t) as u8, 6, (9.0 + 4.0 * t) as u8, 255];
        px.extend(std::iter::repeat_n(row, w as usize));
    }
    // The logo: at most 62 % of the width and 46 % of the height.
    let scale = (w as f32 * 0.62 / *lw as f32).min(h as f32 * 0.46 / *lh as f32);
    let (dw, dh) = (((*lw as f32 * scale) as u32).max(1), ((*lh as f32 * scale) as u32).max(1));
    let (x0, y0) = ((w - dw.min(w)) / 2, (h as f32 * 0.50 - dh as f32 / 2.0).max(0.0) as u32);
    for dy in 0..dh.min(h.saturating_sub(y0)) {
        let sy = ((dy as f32 + 0.5) / scale - 0.5).clamp(0.0, (*lh - 1) as f32);
        for dx in 0..dw.min(w - x0) {
            let sx = ((dx as f32 + 0.5) / scale - 0.5).clamp(0.0, (*lw - 1) as f32);
            let [r, g, b, a] = sample(rgba, *lw, *lh, sx, sy);
            if a == 0 {
                continue;
            }
            let at = (y0 + dy) as usize * w as usize + (x0 + dx) as usize;
            let under = px[at];
            let mix = |f: u8, u: u8| ((f as u32 * a as u32 + u as u32 * (255 - a as u32)) / 255) as u8;
            px[at] = [mix(r, under[0]), mix(g, under[1]), mix(b, under[2]), 255];
        }
    }
    // The bar under the logo.
    let (bw, bh) = ((w as f32 * 0.30) as u32, (h / 180).max(4));
    let (bx, by) = ((w - bw) / 2, (y0 + dh + h / 24).min(h.saturating_sub(bh + 1)));
    let filled = (bw as f32 * fraction.clamp(0.0, 1.0)) as u32;
    for y in by..by + bh {
        for x in bx..bx + bw {
            px[y as usize * w as usize + x as usize] =
                if x - bx < filled { [225, 24, 36, 255] } else { [44, 40, 46, 255] };
        }
    }
    Some((w, h, px))
}

/// Bilinear sample of a straight-alpha RGBA picture.
fn sample(rgba: &[u8], w: u32, h: u32, x: f32, y: f32) -> [u8; 4] {
    let (x0, y0) = (x.floor() as u32, y.floor() as u32);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let at = |xx: u32, yy: u32| {
        let i = (yy * w + xx) as usize * 4;
        [rgba[i] as f32, rgba[i + 1] as f32, rgba[i + 2] as f32, rgba[i + 3] as f32]
    };
    let (p00, p10, p01, p11) = (at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1));
    let mut out = [0u8; 4];
    for c in 0..4 {
        let top = p00[c] + (p10[c] - p00[c]) * fx;
        let bottom = p01[c] + (p11[c] - p01[c]) * fx;
        out[c] = (top + (bottom - top) * fy).round().clamp(0.0, 255.0) as u8;
    }
    out
}
