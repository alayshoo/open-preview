//! The UI's colour, taken from the picture every so often.
//!
//! Now and then (when a file starts, after a seek, and every few seconds
//! while it plays) the frame on screen is shrunk on the GPU to 128×72 and
//! read back. Off the UI thread, Material's quantizer and scorer pick the
//! colour that best represents it, as Android does for wallpapers, and the UI
//! fades to a palette built around that colour's hue. A frame with no colour
//! to speak of (black, grey, a fade) leaves the palette as it is; a file whose
//! frames never have any keeps the default deep blue.

use std::sync::mpsc::{self, Receiver};

use eframe::egui_glow::glow::{self, HasContext};
use material_colors::color::Rgb;
use material_colors::hct::Hct;
use material_colors::quantize::{Quantizer, QuantizerCelebi};
use material_colors::score::Score;

use crate::ui::theme::{DEFAULT_HUE, Palette};

pub const SAMPLE_W: i32 = 128;
pub const SAMPLE_H: i32 = 72;

/// Seconds between samples while a video plays.
const EVERY: f64 = 8.0;
/// How long the palette takes to follow a new colour.
const FADE: f64 = 1.2;
/// Hue changes smaller than this, in degrees, aren't worth a fade.
const MIN_SHIFT: f64 = 8.0;

/// A frame, shrunk: RGBA, 8 bits a channel. `pq`: the values are PQ-coded
/// BT.2020 (the HDR path), not sRGB.
pub struct Sample {
    pub rgba: Vec<u8>,
    pub pq: bool,
}

/// GL objects for shrinking a frame and reading it back.
pub struct Sampler {
    fbo: glow::Framebuffer,
    texture: glow::Texture,
}

impl Sampler {
    pub unsafe fn new(gl: &glow::Context) -> Result<Self, String> {
        unsafe {
            let texture = gl.create_texture()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                SAMPLE_W,
                SAMPLE_H,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );
            gl.bind_texture(glow::TEXTURE_2D, None);
            let fbo = gl.create_framebuffer()?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(texture), 0);
            let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            if status != glow::FRAMEBUFFER_COMPLETE {
                gl.delete_framebuffer(fbo);
                gl.delete_texture(texture);
                return Err(format!("sample framebuffer incomplete: {status:#x}"));
            }
            Ok(Sampler { fbo, texture })
        }
    }

    /// Shrinks what `source` (0: the window) holds, `w`×`h`, and reads it
    /// back. Leaves no framebuffer bound; the caller binds its own again.
    pub unsafe fn grab(&self, gl: &glow::Context, source: u32, w: i32, h: i32, pq: bool) -> Sample {
        let mut rgba = vec![0u8; (SAMPLE_W * SAMPLE_H * 4) as usize];
        unsafe {
            let source = std::num::NonZeroU32::new(source).map(glow::NativeFramebuffer);
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, source);
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(self.fbo));
            gl.blit_framebuffer(0, 0, w, h, 0, 0, SAMPLE_W, SAMPLE_H, glow::COLOR_BUFFER_BIT, glow::LINEAR);
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(self.fbo));
            gl.bind_buffer(glow::PIXEL_PACK_BUFFER, None);
            gl.pixel_store_i32(glow::PACK_ALIGNMENT, 4);
            gl.read_pixels(0, 0, SAMPLE_W, SAMPLE_H, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut rgba)));
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        }
        Sample { rgba, pq }
    }

    pub fn destroy(self, gl: &glow::Context) {
        unsafe {
            gl.delete_framebuffer(self.fbo);
            gl.delete_texture(self.texture);
        }
    }
}

/// The hue (HCT) that best stands for the frame, or `None` if it has no
/// colour worth following.
pub fn seed_hue(sample: &Sample) -> Option<f64> {
    let pixels: Vec<Rgb> = sample
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| if sample.pq { pq_to_srgb(p[0], p[1], p[2]) } else { Rgb::new(p[0], p[1], p[2]) })
        .collect();
    // Mostly black (a fade, a dark scene's letterboxing): not this time.
    let lit = pixels.iter().filter(|p| p.red.max(p.green).max(p.blue) > 24).count();
    if lit * 5 < pixels.len() {
        return None;
    }
    let quantized = QuantizerCelebi::quantize(&pixels, 128);
    // A grey that the scorer, which drops low-chroma colours, can't return
    // except as its fallback: "nothing here".
    let none = Rgb::new(1, 2, 3);
    let best = *Score::score(&quantized.color_to_count, Some(1), Some(none), Some(true)).first()?;
    (best != none).then(|| Hct::new(best).get_hue())
}

/// A PQ-coded BT.2020 pixel as sRGB, with SDR white at 203 nits.
pub(crate) fn pq_to_srgb(r: u8, g: u8, b: u8) -> Rgb {
    fn eotf(v: u8) -> f64 {
        // SMPTE ST 2084, to nits.
        let (m1, m2) = (0.1593017578125, 78.84375);
        let (c1, c2, c3) = (0.8359375, 18.8515625, 18.6875);
        let e = (v as f64 / 255.0).powf(1.0 / m2);
        10000.0 * ((e - c1).max(0.0) / (c2 - c3 * e)).powf(1.0 / m1)
    }
    let [r, g, b] = [eotf(r) / 203.0, eotf(g) / 203.0, eotf(b) / 203.0];
    // BT.2020 to BT.709 primaries, both linear.
    let lin = [
        1.6605 * r - 0.5876 * g - 0.0728 * b,
        -0.1246 * r + 1.1329 * g - 0.0083 * b,
        -0.0182 * r - 0.1006 * g + 1.1187 * b,
    ];
    let enc = |v: f64| {
        let v = v.clamp(0.0, 1.0);
        let s = if v <= 0.0031308 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
        (s * 255.0).round() as u8
    };
    Rgb::new(enc(lin[0]), enc(lin[1]), enc(lin[2]))
}

/// When to sample, and the palette fading between what the samples say.
pub struct Accent {
    from: Palette,
    to: Palette,
    started: f64,
    hue: f64,
    last_sample: f64,
    last_pos: f64,
    /// When the current file finished loading; `None` while there isn't one.
    file_since: Option<f64>,
    /// Whether a sample of this file has given a colour yet.
    file_colored: bool,
    pending: Option<Receiver<Option<f64>>>,
}

impl Default for Accent {
    fn default() -> Self {
        let p = Palette::from_hue(DEFAULT_HUE);
        Accent {
            from: p,
            to: p,
            started: 0.0,
            hue: DEFAULT_HUE,
            last_sample: f64::NEG_INFINITY,
            last_pos: f64::NAN,
            file_since: None,
            file_colored: false,
            pending: None,
        }
    }
}

impl Accent {
    /// Call once a frame. `video`: a video is open and showing frames.
    /// Returns whether to grab this frame for a sample.
    pub fn want_sample(&mut self, now: f64, video: bool, pos: f64) -> bool {
        if !video {
            if self.file_since.take().is_some() {
                // Back to the empty window: back to blue.
                self.go_to(now, DEFAULT_HUE);
            }
            return false;
        }
        let since = *self.file_since.get_or_insert_with(|| {
            self.file_colored = false;
            self.last_pos = f64::NAN;
            now
        });
        if self.pending.is_some() || now - since < 0.4 {
            return false;
        }
        let due = self.last_pos.is_nan()
            || (now - self.last_sample >= EVERY && (pos - self.last_pos).abs() > 0.5)
            || (now - self.last_sample >= 0.5 && (pos - self.last_pos).abs() > EVERY * 2.0);
        if due {
            self.last_sample = now;
            self.last_pos = pos;
        }
        due
    }

    /// A new file is loading: its first frames get sampled afresh.
    pub fn new_file(&mut self) {
        self.file_since = None;
    }

    /// Hands a grabbed frame to a worker to find its colour.
    pub fn analyse(&mut self, sample: Sample) {
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(seed_hue(&sample));
        });
    }

    /// The palette for this frame, and whether it's still changing.
    pub fn palette(&mut self, now: f64) -> (Palette, bool) {
        if let Some(rx) = &self.pending
            && let Ok(result) = rx.try_recv()
        {
            self.pending = None;
            match result {
                Some(hue) => {
                    self.file_colored = true;
                    self.go_to(now, hue);
                }
                None if !self.file_colored => self.go_to(now, DEFAULT_HUE),
                None => {}
            }
        }
        let (palette, t) = self.palette_at(now);
        (palette, t < 1.0 || self.pending.is_some())
    }

    fn go_to(&mut self, now: f64, hue: f64) {
        let shift = ((hue - self.hue).rem_euclid(360.0)).min((self.hue - hue).rem_euclid(360.0));
        if shift < MIN_SHIFT {
            return;
        }
        let (current, _) = self.palette_at(now);
        self.from = current;
        self.to = Palette::from_hue(hue);
        self.hue = hue;
        self.started = now;
    }

    fn palette_at(&self, now: f64) -> (Palette, f32) {
        let t = ((now - self.started) / FADE).clamp(0.0, 1.0) as f32;
        let eased = t * t * (3.0 - 2.0 * t);
        (self.from.lerp(&self.to, eased), t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(r: u8, g: u8, b: u8) -> Sample {
        Sample { rgba: [r, g, b, 255].repeat((SAMPLE_W * SAMPLE_H) as usize), pq: false }
    }

    #[test]
    fn coloured_frames_give_their_hue() {
        // A green field and a blue sky, as hues on HCT's wheel.
        let green = seed_hue(&solid(0x44, 0x6d, 0x46)).unwrap();
        assert!((120.0..170.0).contains(&green), "{green}");
        let blue = seed_hue(&solid(0x32, 0x5d, 0x96)).unwrap();
        assert!((240.0..280.0).contains(&blue), "{blue}");
    }

    #[test]
    fn grey_and_black_frames_give_none() {
        assert_eq!(seed_hue(&solid(0x80, 0x80, 0x80)), None);
        assert_eq!(seed_hue(&solid(0, 0, 0)), None);
    }

    #[test]
    fn pq_white_is_white() {
        // 203 nits of PQ is SDR white: code value ~0.58.
        let v = (0.5807 * 255.0_f64).round() as u8;
        let p = pq_to_srgb(v, v, v);
        assert!(p.red > 245 && p.green > 245 && p.blue > 245, "{p:?}");
    }

    #[test]
    fn palette_fades_and_ignores_small_shifts() {
        let mut a = Accent::default();
        a.go_to(0.0, DEFAULT_HUE + 3.0);
        assert_eq!(a.hue, DEFAULT_HUE);
        a.go_to(0.0, 140.0);
        let (mid, changing) = a.palette(FADE / 2.0);
        assert!(changing);
        let (end, changing) = a.palette(FADE * 2.0);
        assert!(!changing);
        assert_eq!(end, Palette::from_hue(140.0));
        assert_ne!(mid, end);
    }
}
