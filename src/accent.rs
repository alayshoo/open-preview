//! The UI's colour, taken from the picture.
//!
//! When a file starts, and again each time the controls come back after
//! hiding, the frame on screen is shrunk on the GPU to 128×72 and read back;
//! while the controls are up the colour holds still. Off the UI thread,
//! Material's quantizer and scorer pick the colour that best represents it,
//! as Android does for wallpapers, and the UI fades to a palette built around
//! that colour's hue. A frame with no colour to speak of (black, grey, a fade)
//! leaves the palette as it is. A file that opens on one (a fade in, a logo)
//! is tried again every couple of seconds until it shows some colour, for up
//! to half a minute; one that never does gets the default deep blue.

use std::sync::mpsc::{self, Receiver, TryRecvError};

use eframe::egui_glow::glow::{self, HasContext};
use material_colors::color::Rgb;
use material_colors::hct::Hct;
use material_colors::quantize::{Quantizer, QuantizerCelebi};
use material_colors::score::Score;

use crate::ui::theme::{DEFAULT_HUE, Palette};

pub const SAMPLE_W: i32 = 128;
pub const SAMPLE_H: i32 = 72;

/// How long the palette takes to follow a new file's colour.
const FADE: f64 = 1.2;
/// The same when the controls come back: short, so the colour has settled by
/// about the time they have faded in (0.15 s), the frame's read back and
/// analysis (a few frames) included.
const QUICK_FADE: f64 = 0.1;
/// A file's opening frames are tried this often, this many times, until one
/// has a colour.
const RETRY: f64 = 2.0;
const TRIES: u32 = 15;
/// Hue changes smaller than this, in degrees, aren't worth a fade.
const MIN_SHIFT: f64 = 8.0;

/// A frame, shrunk: RGBA, 8 bits a channel. `pq`: the values are PQ-coded
/// BT.2020 (the HDR path), not sRGB.
pub struct Sample {
    pub rgba: Vec<u8>,
    pub pq: bool,
}

/// The frame is first blitted to this size, then averaged down by mipmaps to
/// `SAMPLE_W`×`SAMPLE_H` (two levels), so every pixel of the sample stands for
/// a patch of the picture rather than a single point of it.
const SHRINK_LEVELS: i32 = 2;
/// How long a read back may take before it's given up on.
const STALE: std::time::Duration = std::time::Duration::from_secs(2);

/// GL objects for shrinking a frame and reading it back without stalling:
/// the read goes into a pixel buffer, and is picked up a frame or two later
/// once its fence has passed.
pub struct Sampler {
    texture: glow::Texture,
    /// Level 0 of `texture`, to blit into.
    big: glow::Framebuffer,
    /// The level `SHRINK_LEVELS` of `texture`, to read from.
    small: glow::Framebuffer,
    pbo: glow::Buffer,
    in_flight: Option<(GlFence, bool, std::time::Instant)>,
}

/// A GL sync object. It's a raw pointer, but only ever used on the GL thread,
/// as the rest of `Sampler` is.
#[derive(Clone, Copy)]
struct GlFence(glow::Fence);
// SAFETY: see above; the handle is never touched off the GL thread.
unsafe impl Send for GlFence {}

impl Sampler {
    pub unsafe fn new(gl: &glow::Context) -> Result<Self, String> {
        // Fences, mapped buffers and blits: GL 3.2, or GLES 3.0. Older
        // contexts don't have the functions, and glow would panic on them.
        let v = gl.version();
        if (v.major, v.minor) < if v.is_embedded { (3, 0) } else { (3, 2) } {
            return Err(format!("needs OpenGL 3.2 or OpenGL ES 3.0, have {}.{}", v.major, v.minor));
        }
        unsafe {
            let texture = gl.create_texture()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            for level in 0..=SHRINK_LEVELS {
                let (w, h) = (SAMPLE_W << (SHRINK_LEVELS - level), SAMPLE_H << (SHRINK_LEVELS - level));
                let empty = glow::PixelUnpackData::Slice(None);
                gl.tex_image_2d(glow::TEXTURE_2D, level, glow::RGBA8 as i32, w, h, 0, glow::RGBA, glow::UNSIGNED_BYTE, empty);
            }
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAX_LEVEL, SHRINK_LEVELS);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR_MIPMAP_LINEAR as i32);
            gl.bind_texture(glow::TEXTURE_2D, None);
            let pbo = gl.create_buffer()?;
            gl.bind_buffer(glow::PIXEL_PACK_BUFFER, Some(pbo));
            gl.buffer_data_size(glow::PIXEL_PACK_BUFFER, SAMPLE_W * SAMPLE_H * 4, glow::STREAM_READ);
            gl.bind_buffer(glow::PIXEL_PACK_BUFFER, None);
            let mut fbos = Vec::new();
            let mut status = glow::FRAMEBUFFER_COMPLETE;
            for level in [0, SHRINK_LEVELS] {
                let fbo = gl.create_framebuffer()?;
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
                gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(texture), level);
                let s = gl.check_framebuffer_status(glow::FRAMEBUFFER);
                if s != glow::FRAMEBUFFER_COMPLETE {
                    status = s;
                }
                fbos.push(fbo);
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            let sampler = Sampler { texture, big: fbos[0], small: fbos[1], pbo, in_flight: None };
            if status != glow::FRAMEBUFFER_COMPLETE {
                sampler.destroy(gl);
                return Err(format!("sample framebuffer incomplete: {status:#x}"));
            }
            Ok(sampler)
        }
    }

    /// A read is under way. One that hasn't come back in a couple of seconds
    /// (the window minimised, so nothing polls; a lost device) no longer
    /// counts, and the next `start` drops it.
    pub fn busy(&self) -> bool {
        self.in_flight.is_some_and(|(_, _, at)| at.elapsed() < STALE)
    }

    /// Starts shrinking what `source` (0: the window) holds, `w`×`h`; `poll`
    /// gives the result. Does nothing while a read is under way. Leaves no
    /// framebuffer or pixel buffer bound; the caller binds its own again.
    pub unsafe fn start(&mut self, gl: &glow::Context, source: u32, w: i32, h: i32, pq: bool) {
        if self.busy() {
            return;
        }
        unsafe {
            if let Some((GlFence(fence), _, _)) = self.in_flight.take() {
                gl.delete_sync(fence);
            }
            let source = std::num::NonZeroU32::new(source).map(glow::NativeFramebuffer);
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, source);
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(self.big));
            let (bw, bh) = (SAMPLE_W << SHRINK_LEVELS, SAMPLE_H << SHRINK_LEVELS);
            gl.blit_framebuffer(0, 0, w, h, 0, 0, bw, bh, glow::COLOR_BUFFER_BIT, glow::LINEAR);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.texture));
            gl.generate_mipmap(glow::TEXTURE_2D);
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(self.small));
            gl.bind_buffer(glow::PIXEL_PACK_BUFFER, Some(self.pbo));
            // Whatever mpv left, a tight read from the start.
            gl.pixel_store_i32(glow::PACK_ALIGNMENT, 4);
            gl.pixel_store_i32(glow::PACK_ROW_LENGTH, 0);
            gl.pixel_store_i32(glow::PACK_SKIP_ROWS, 0);
            gl.pixel_store_i32(glow::PACK_SKIP_PIXELS, 0);
            gl.read_pixels(0, 0, SAMPLE_W, SAMPLE_H, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::BufferOffset(0));
            gl.bind_buffer(glow::PIXEL_PACK_BUFFER, None);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            if let Ok(fence) = gl.fence_sync(glow::SYNC_GPU_COMMANDS_COMPLETE, 0) {
                gl.flush();
                self.in_flight = Some((GlFence(fence), pq, std::time::Instant::now()));
            }
        }
    }

    /// The shrunk frame, once the GPU has it ready.
    pub unsafe fn poll(&mut self, gl: &glow::Context) -> Option<Sample> {
        let (GlFence(fence), pq, _) = self.in_flight?;
        unsafe {
            let state = gl.client_wait_sync(fence, 0, 0);
            if state == glow::TIMEOUT_EXPIRED {
                return None;
            }
            gl.delete_sync(fence);
            self.in_flight = None;
            if state == glow::WAIT_FAILED {
                return None;
            }
            let len = (SAMPLE_W * SAMPLE_H * 4) as usize;
            gl.bind_buffer(glow::PIXEL_PACK_BUFFER, Some(self.pbo));
            let ptr = gl.map_buffer_range(glow::PIXEL_PACK_BUFFER, 0, len as i32, glow::MAP_READ_BIT);
            let rgba = (!ptr.is_null()).then(|| std::slice::from_raw_parts(ptr, len).to_vec());
            if !ptr.is_null() {
                gl.unmap_buffer(glow::PIXEL_PACK_BUFFER);
            }
            gl.bind_buffer(glow::PIXEL_PACK_BUFFER, None);
            rgba.map(|rgba| Sample { rgba, pq })
        }
    }

    pub fn destroy(self, gl: &glow::Context) {
        unsafe {
            if let Some((GlFence(fence), _, _)) = self.in_flight {
                gl.delete_sync(fence);
            }
            gl.delete_framebuffer(self.big);
            gl.delete_framebuffer(self.small);
            gl.delete_buffer(self.pbo);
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

/// What the window shows, for sampling.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Showing {
    /// No file, or one without a picture.
    Nothing,
    /// A file is opening.
    Loading,
    /// Video frames.
    Video,
    /// Video, paused: the same frame for as long as it stays.
    Paused,
}

/// When to sample, and the palette fading between what the samples say.
pub struct Accent {
    from: Palette,
    to: Palette,
    started: f64,
    /// How long the current fade takes.
    fade: f64,
    hue: f64,
    /// How many of this file's opening frames have been asked for, and when
    /// the last was.
    tries: u32,
    last_try: f64,
    /// The controls came back: sample the frame they come back over.
    resample: bool,
    /// The fade the next sample's colour gets.
    next_fade: f64,
    /// When the current file finished loading; `None` while there isn't one.
    file_since: Option<f64>,
    /// Whether a sample of this file has given a colour yet.
    file_colored: bool,
    /// When the frame being grabbed was asked for.
    awaiting: Option<f64>,
    pending: Option<Receiver<Option<f64>>>,
}

impl Default for Accent {
    fn default() -> Self {
        let p = Palette::from_hue(DEFAULT_HUE);
        Accent {
            from: p,
            to: p,
            started: 0.0,
            fade: FADE,
            hue: DEFAULT_HUE,
            tries: 0,
            last_try: f64::NEG_INFINITY,
            resample: false,
            next_fade: FADE,
            file_since: None,
            file_colored: false,
            awaiting: None,
            pending: None,
        }
    }
}

impl Accent {
    /// Call once a frame. Returns whether to grab this frame for a sample.
    pub fn want_sample(&mut self, now: f64, state: Showing) -> bool {
        match state {
            // Between files the last colour stays, so a playlist doesn't
            // flash blue at every change.
            Showing::Loading => return false,
            // The empty window, or a file with no picture: blue.
            Showing::Nothing => {
                self.file_since = None;
                self.next_fade = FADE;
                self.go_to(now, DEFAULT_HUE);
                return false;
            }
            Showing::Video | Showing::Paused => {}
        }
        let paused = state == Showing::Paused;
        let since = *self.file_since.get_or_insert_with(|| {
            self.file_colored = false;
            self.tries = 0;
            self.resample = false;
            now
        });
        // One frame at a time. One asked for that never came (no render that
        // frame, no sampler) is given up on after a while, as a frame with no
        // colour.
        if self.awaiting.is_some_and(|t| now - t >= 2.0) {
            self.awaiting = None;
            self.no_colour(now);
        }
        if self.pending.is_some() || self.awaiting.is_some() || now - since < 0.4 {
            return false;
        }
        // Until the file has shown a colour, its opening frames: every couple
        // of seconds while it plays (a paused frame won't change), and at once
        // for controls that come back meanwhile.
        let opening = !self.file_colored && self.tries < TRIES;
        if opening && (self.tries == 0 || self.resample || (!paused && now - self.last_try >= RETRY)) {
            self.tries += 1;
            self.last_try = now;
            self.next_fade = if self.resample { QUICK_FADE } else { FADE };
            self.resample = false;
            self.awaiting = Some(now);
            return true;
        }
        if self.resample && !opening {
            self.next_fade = QUICK_FADE;
            self.resample = false;
            self.awaiting = Some(now);
            return true;
        }
        false
    }

    /// The controls are coming back after hiding: they take the colour of
    /// the frame they come back over, and keep it while they stay.
    /// A frame already on its way is the one they come back over.
    pub fn controls_shown(&mut self) {
        if self.awaiting.is_none() && self.pending.is_none() {
            self.resample = true;
        }
    }

    /// A new file is loading: its first frames get sampled afresh, and a
    /// result still coming for the last one is dropped.
    pub fn new_file(&mut self) {
        self.file_since = None;
        self.awaiting = None;
        self.pending = None;
    }

    /// Hands a grabbed frame to a worker to find its colour.
    /// A frame that wasn't asked for (the last file's, read back late) is
    /// dropped.
    pub fn analyse(&mut self, sample: Sample) {
        if self.awaiting.take().is_none() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(seed_hue(&sample));
        });
    }

    /// The palette for this frame, and whether it's still changing.
    pub fn palette(&mut self, now: f64) -> (Palette, bool) {
        let result = match self.pending.as_ref().map(Receiver::try_recv) {
            Some(Ok(result)) => Some(result),
            // The worker died (a panic in the quantizer): no colour this time.
            Some(Err(TryRecvError::Disconnected)) => Some(None),
            Some(Err(TryRecvError::Empty)) | None => None,
        };
        if let Some(result) = result {
            self.pending = None;
            match result {
                Some(hue) => {
                    self.file_colored = true;
                    self.go_to(now, hue);
                }
                None => self.no_colour(now),
            }
        }
        let (palette, t) = self.palette_at(now);
        (palette, t < 1.0 || self.pending.is_some())
    }

    /// A sample with no colour: a file that never showed one goes blue, once
    /// it's done trying.
    fn no_colour(&mut self, now: f64) {
        if !self.file_colored && self.tries >= TRIES {
            self.next_fade = FADE;
            self.go_to(now, DEFAULT_HUE);
        }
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
        self.fade = self.next_fade;
    }

    fn palette_at(&self, now: f64) -> (Palette, f32) {
        let t = ((now - self.started) / self.fade).clamp(0.0, 1.0) as f32;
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

    /// What the worker would say about the frame that was asked for.
    fn answer(a: &mut Accent, now: f64, hue: Option<f64>) {
        assert!(a.awaiting.take().is_some(), "no frame was asked for");
        let (tx, rx) = mpsc::channel();
        tx.send(hue).unwrap();
        a.pending = Some(rx);
        a.palette(now);
    }

    #[test]
    fn samples_once_then_only_when_the_controls_come_back() {
        let mut a = Accent::default();
        assert!(!a.want_sample(0.0, Showing::Video), "too soon after the file starts");
        assert!(a.want_sample(0.5, Showing::Video), "the file's first frame");
        answer(&mut a, 0.6, Some(140.0));
        assert_eq!(a.hue, 140.0);
        // Plays on with the colour held: no more samples.
        for t in 1..600 {
            assert!(!a.want_sample(t as f64, Showing::Video));
        }
        a.controls_shown();
        assert!(a.want_sample(600.0, Showing::Video));
        assert_eq!(a.next_fade, QUICK_FADE);
        answer(&mut a, 600.1, Some(30.0));
        assert!(!a.want_sample(601.0, Showing::Video));
        // A new file starts over with a full fade.
        a.new_file();
        assert!(a.want_sample(602.0, Showing::Video) || a.want_sample(602.5, Showing::Video));
        assert_eq!(a.next_fade, FADE);
    }

    #[test]
    fn a_file_that_opens_on_black_is_tried_again() {
        let mut a = Accent::default();
        a.go_to(0.0, 140.0); // the last file's colour
        a.new_file();
        a.want_sample(10.0, Showing::Video);
        assert!(a.want_sample(10.5, Showing::Video));
        answer(&mut a, 10.6, None);
        assert_eq!(a.hue, 140.0, "a black frame changes nothing");
        assert!(!a.want_sample(11.0, Showing::Video));
        assert!(a.want_sample(12.6, Showing::Video), "tried again");
        answer(&mut a, 12.7, Some(30.0));
        assert_eq!(a.hue, 30.0);
        assert!(!a.want_sample(20.0, Showing::Video), "and then held");
        // One that never shows a colour gives up, on blue.
        a.new_file();
        let mut t = 30.0;
        a.want_sample(t, Showing::Video);
        let mut asked = 0;
        while t < 100.0 {
            t += 0.5;
            if a.want_sample(t, Showing::Video) {
                asked += 1;
                answer(&mut a, t, None);
            }
        }
        assert_eq!(asked, TRIES);
        assert_eq!(a.hue, DEFAULT_HUE);
    }

    #[test]
    fn controls_back_during_the_opening_sample_take_its_colour() {
        let mut a = Accent::default();
        a.want_sample(0.0, Showing::Video);
        a.controls_shown();
        assert!(a.want_sample(0.5, Showing::Video));
        answer(&mut a, 0.6, Some(140.0));
        assert!(!a.want_sample(0.7, Showing::Video), "no second sample straight after");
    }

    #[test]
    fn controls_back_mid_sample_take_its_colour() {
        let mut a = Accent::default();
        assert!(a.want_sample(0.0, Showing::Video) || a.want_sample(0.5, Showing::Video));
        a.controls_shown(); // while the frame is read back
        answer(&mut a, 0.6, Some(140.0));
        assert!(!a.want_sample(0.7, Showing::Video), "no second sample straight after");
    }

    #[test]
    fn controls_back_on_a_black_opening_try_at_once() {
        let mut a = Accent::default();
        a.want_sample(0.0, Showing::Video);
        assert!(a.want_sample(0.5, Showing::Video));
        answer(&mut a, 0.6, None);
        a.controls_shown();
        assert!(a.want_sample(1.0, Showing::Video), "not at the next 2 s retry");
        assert_eq!(a.next_fade, QUICK_FADE);
    }

    #[test]
    fn a_paused_black_frame_keeps_its_tries() {
        let mut a = Accent::default();
        a.want_sample(0.0, Showing::Paused);
        assert!(a.want_sample(0.5, Showing::Paused));
        answer(&mut a, 0.6, None);
        for t in 1..100 {
            assert!(!a.want_sample(t as f64, Showing::Paused));
        }
        assert!(a.want_sample(100.0, Showing::Video), "tries again once it plays");
    }

    #[test]
    fn a_frame_that_never_comes_counts_as_no_colour() {
        let mut a = Accent::default();
        a.go_to(0.0, 140.0);
        a.want_sample(0.0, Showing::Video);
        let mut t = 0.0;
        while t < 200.0 {
            t += 0.5;
            a.want_sample(t, Showing::Video); // never answered: no sampler
        }
        assert_eq!(a.hue, DEFAULT_HUE);
    }

    #[test]
    fn a_dead_worker_ends_the_sample() {
        let mut a = Accent::default();
        let (tx, rx) = mpsc::channel::<Option<f64>>();
        a.pending = Some(rx);
        drop(tx);
        let (_, changing) = a.palette(10.0);
        assert!(!changing);
        assert!(a.pending.is_none());
        // And sampling goes on.
        assert!(a.want_sample(10.0, Showing::Video) || a.want_sample(10.5, Showing::Video));
    }

    #[test]
    fn colour_holds_between_files() {
        let mut a = Accent::default();
        a.go_to(0.0, 140.0);
        a.new_file();
        assert!(!a.want_sample(5.0, Showing::Loading));
        assert_eq!(a.hue, 140.0);
        // A result for the last file, arriving late, is dropped, and so is a
        // frame it grabbed.
        assert!(a.pending.is_none());
        a.analyse(Sample { rgba: vec![0; 4], pq: false });
        assert!(a.pending.is_none());
        // Closing the file goes back to blue.
        a.want_sample(6.0, Showing::Nothing);
        assert_eq!(a.hue, DEFAULT_HUE);
    }
}
