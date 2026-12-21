use std::sync::{Arc, Mutex};

use eframe::egui_glow;
use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Align2, Area, Color32, CornerRadius, CursorIcon, Event, FontId, Id, Key, Modifiers, MouseWheelUnit, Order, Pos2,
    Rect, ResizeDirection, ScrollArea, Sense, Shadow, Stroke, StrokeKind, Ui, UiBuilder, Vec2, ViewportCommand,
    WindowLevel, pos2, vec2,
};
use egui_glow::glow::{self, HasContext};
use serde::{Deserialize, Serialize};

use crate::accent::{Accent, Sample, Sampler, Showing};
use crate::formats::{self, is_subtitle};
use crate::hdr;
use crate::mpv::{Mpv, ProcAddress, RenderContext};
use crate::platform;
use crate::player::{Player, TrackKind, format_time};
use crate::ui::icons::{self, Icon};
use crate::ui::theme;
use crate::ui::widgets::{self, ButtonKind, GroupPos, SeekBar, SeekEvent, SliderEvent, WindowGlyph};

/// Seconds of pointer inactivity before the controls fade out.
const HIDE_AFTER: f64 = 2.2;
/// mpv's `sub-font-size`: subtitle size in pixels for a window 720 px tall.
pub const SUB_FONT_SIZE: f64 = 46.0;
/// The smallest subtitles get, in points, however small the window.
const MIN_SUB_SIZE: f64 = 24.0;
/// Title bar window controls: 44×32, side by side, kept the same distance
/// from the window's top and side edges.
const CONTROL_W: f32 = 44.0;
const CONTROL_H: f32 = 32.0;
const CHROME_INSET: f32 = 8.0;
const TOP_BAR_H: f32 = CONTROL_H + 2.0 * CHROME_INSET;
const EDGE_GRIP: f32 = 6.0;
const SPEEDS: &[f64] = &[0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 3.0];
/// The speeds the speed menu offers as buttons; `[` and `]` step through all of `SPEEDS`.
const QUICK_SPEEDS: &[f64] = &[0.5, 0.75, 1.0, 1.25, 1.5, 2.0];

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    volume: f64,
    muted: bool,
    sub_scale: f64,
    show_remaining: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { volume: 80.0, muted: false, sub_scale: 1.0, show_remaining: false }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Menu {
    Subtitles,
    Audio,
    Speed,
    /// What the control row had no room for.
    More,
}

/// The optional parts of the control row, in no particular order; see
/// `bottom_bar` for the priority.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    Mute,
    Volume,
    Skip,
    Playlist,
    Duration,
    Subs,
    Audio,
    Speed,
    Help,
}

impl Slot {
    /// Left out of the row, these move into the More menu. The rest have
    /// other ways in: the seek bar, the wheel, the keyboard.
    fn in_more(self) -> bool {
        matches!(self, Slot::Subs | Slot::Audio | Slot::Speed | Slot::Help)
    }

    /// The button that opens `menu`.
    fn of(menu: Menu) -> Option<Slot> {
        match menu {
            Menu::Subtitles => Some(Slot::Subs),
            Menu::Audio => Some(Slot::Audio),
            Menu::Speed => Some(Slot::Speed),
            Menu::More => None,
        }
    }
}

#[derive(Default)]
struct Video {
    ctx: Option<RenderContext>,
    error: Option<String>,
    /// Made the first time HDR video plays on an HDR screen.
    hdr: Option<hdr::Output>,
    /// Why HDR output couldn't be had; it isn't tried again.
    hdr_error: Option<String>,
    /// This frame goes out as HDR, to this screen. `None`: the window's own
    /// surface, as SDR.
    hdr_frame: Option<hdr::Display>,
    /// Grab this frame for the UI's colour (see `accent`).
    sample_request: bool,
    /// The last frame grabbed, waiting to be analysed.
    sample: Option<Sample>,
    sampler: Option<Sampler>,
    /// Why frames can't be grabbed; they aren't tried again.
    sampler_error: Option<String>,
}

pub struct OpenPreviewApp {
    player: Player,
    video: Arc<Mutex<Video>>,
    get_proc: Option<Arc<ProcAddress>>,
    settings: Settings,

    last_activity: f64,
    top_rect: Rect,
    bottom_rect: Rect,
    menu: Option<(Menu, Rect)>,
    /// Controls the row had no room for this frame, offered under More.
    more: Vec<Slot>,
    scrubbing: Option<f64>,
    last_scrub_sent: f64,
    toast: Option<(String, f64)>,
    /// When the volume last changed: its readout shows a while.
    volume_osd: Option<f64>,
    /// When play/pause was last toggled, and to what.
    flash: Option<(Icon, f64)>,
    /// The colour taken from the picture.
    accent: Accent,
    was_loading: bool,
    /// When the current file finished loading.
    loaded_at: f64,
    /// Always on top. The window is already the picture-in-picture; pinning
    /// keeps it above other apps when it loses focus.
    pinned: bool,
    show_help: bool,
    /// Last `sub-pos` sent to mpv; subtitles ease up above the control bar.
    sub_pos: f64,
    /// Last `sub-scale` sent to mpv: the user's size, raised in a small
    /// window; see `MIN_SUB_SIZE`.
    sub_scale: f64,
    /// Whether we're the default video player (Windows only); re-checked when
    /// the window regains focus, e.g. on the way back from Settings.
    is_default_player: Option<bool>,
    was_focused: bool,
    /// Size of the open menu last frame; see `show_menu`.
    menu_size: Option<Vec2>,
    press_on_edge: bool,
    /// The video's shape changed and the window hasn't been fitted to it yet;
    /// held while maximised or mid-drag.
    fit_pending: bool,
    wheel_accum: f32,
    window_title: String,
    /// Files from the command line, opened once the video output exists.
    pending_files: Vec<String>,
    /// The HDR screen mpv was last told to render for; see `update_hdr`.
    hdr_target: Option<hdr::Display>,
}

impl OpenPreviewApp {
    pub fn new(cc: &eframe::CreationContext<'_>, mpv: Mpv, files: Vec<String>) -> Self {
        theme::install(&cc.egui_ctx);
        platform::init(cc);

        let settings: Settings = cc.storage.and_then(|s| eframe::get_value(s, eframe::APP_KEY)).unwrap_or_default();

        let mut mpv = mpv;
        let ctx = cc.egui_ctx.clone();
        mpv.set_wakeup_callback(move || ctx.request_repaint());
        mpv.set_double("volume", settings.volume);
        mpv.set_flag("mute", settings.muted);

        let player = Player::new(Arc::new(mpv));

        OpenPreviewApp {
            player,
            video: Arc::default(),
            get_proc: cc.get_proc_address.clone(),
            settings,
            last_activity: 0.0,
            top_rect: Rect::NOTHING,
            bottom_rect: Rect::NOTHING,
            menu: None,
            more: Vec::new(),
            scrubbing: None,
            last_scrub_sent: 0.0,
            toast: None,
            volume_osd: None,
            flash: None,
            accent: Accent::default(),
            was_loading: false,
            loaded_at: f64::NEG_INFINITY,
            pinned: false,
            show_help: false,
            sub_pos: 100.0,
            sub_scale: 0.0,
            menu_size: None,
            is_default_player: platform::is_default_video_player(),
            was_focused: true,
            press_on_edge: false,
            fit_pending: false,
            wheel_accum: 0.0,
            window_title: String::new(),
            hdr_target: None,
            pending_files: files,
        }
    }

    fn toast(&mut self, ctx: &egui::Context, text: impl Into<String>) {
        self.toast = Some((text.into(), ctx.input(|i| i.time)));
    }

    // --- window management --------------------------------------------------

    fn is_maximized(ctx: &egui::Context) -> bool {
        ctx.input(|i| i.viewport().maximized.unwrap_or(false))
    }

    fn toggle_maximized(ctx: &egui::Context) {
        ctx.send_viewport_cmd(ViewportCommand::Maximized(!Self::is_maximized(ctx)));
    }

    fn toggle_pin(&mut self, ctx: &egui::Context) {
        self.pinned = !self.pinned;
        let level = if self.pinned { WindowLevel::AlwaysOnTop } else { WindowLevel::Normal };
        ctx.send_viewport_cmd(ViewportCommand::WindowLevel(level));
        self.toast(ctx, if self.pinned { "Pinned on top" } else { "Unpinned" });
    }

    /// Resizes the window to hug the video when a new video size arrives.
    fn fit_window_to_video(&mut self, ctx: &egui::Context) {
        let Some(aspect) = self.player.aspect() else { return };
        let info = ctx.input(|i| i.viewport().clone());
        let Some(inner) = info.inner_rect else { return };
        // The monitor's work area (no taskbar) where the platform knows it.
        let ppp = ctx.pixels_per_point();
        let work = platform::work_area().map(|r| Rect::from_min_max(r.min / ppp, r.max / ppp));
        let monitor = work.map_or(info.monitor_size.unwrap_or(vec2(1920.0, 1080.0)), |w| w.size());
        // Keep the window's area, so 16:9 and 9:16 swap shapes instead of a
        // portrait video squeezing into the old width.
        let area = inner.width() * inner.height();
        let mut size = vec2((area * aspect).sqrt(), (area / aspect).sqrt());
        let max = monitor * 0.88;
        size *= (max.x / size.x).min(max.y / size.y).min(1.0);
        if (size - inner.size()).abs().max_elem() <= 1.0 {
            return;
        }
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
        // Grow or shrink about the window's centre, kept inside the work area
        // so a window near an edge doesn't grow off it.
        if let Some(outer) = info.outer_rect {
            let outer_size = size + outer.size() - inner.size();
            let mut pos = outer.center() - outer_size / 2.0;
            if let Some(w) = work {
                pos = pos.clamp(w.min, w.min.max(w.max - outer_size));
            }
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos));
        }
    }

    // --- actions ------------------------------------------------------------

    fn open_dialog(&mut self) {
        let files = rfd::FileDialog::new()
            .set_title("Open media")
            .add_filter("Media", &formats::media())
            .add_filter("All files", &["*"])
            .pick_files();
        if let Some(files) = files {
            let paths: Vec<String> = files.iter().map(|p| p.to_string_lossy().into_owned()).collect();
            self.player.open_paths(&paths);
        }
    }

    fn add_subtitle_dialog(&mut self, ctx: &egui::Context) {
        let file = rfd::FileDialog::new()
            .set_title("Add subtitles")
            .add_filter("Subtitles", formats::SUBTITLE)
            .pick_file();
        if let Some(f) = file {
            self.player.mpv.cmd(&["sub-add", &f.to_string_lossy(), "select"]);
            self.toast(ctx, "Subtitles added");
        }
    }

    fn toggle_pause(&mut self, ctx: &egui::Context) {
        if !self.player.has_media() {
            return;
        }
        let icon = if self.player.paused || self.player.eof { Icon::Play } else { Icon::Pause };
        self.player.toggle_pause();
        self.flash = Some((icon, ctx.input(|i| i.time)));
    }

    fn change_volume(&mut self, ctx: &egui::Context, delta: f64) {
        let v = (self.player.volume + delta).clamp(0.0, 150.0).round();
        self.player.set_volume(v);
        self.settings.volume = v;
        self.settings.muted = false;
        self.volume_osd = Some(ctx.input(|i| i.time));
    }

    fn toggle_mute(&mut self, ctx: &egui::Context) {
        let m = !self.player.muted;
        self.player.set_muted(m);
        self.settings.muted = m;
        self.volume_osd = Some(ctx.input(|i| i.time));
    }

    fn set_speed(&mut self, ctx: &egui::Context, s: f64) {
        self.player.set_speed(s);
        self.toast(ctx, format!("Speed {}", speed_label(self.player.speed)));
    }

    fn step_speed(&mut self, ctx: &egui::Context, dir: i32) {
        let cur = self.player.speed;
        let next = if dir > 0 {
            SPEEDS.iter().copied().find(|s| *s > cur + 1e-3).unwrap_or(cur)
        } else {
            SPEEDS.iter().rev().copied().find(|s| *s < cur - 1e-3).unwrap_or(cur)
        };
        self.set_speed(ctx, next);
    }

    /// Selects the next track of `kind` (wrapping through "off" for subtitles).
    fn cycle_track(&mut self, ctx: &egui::Context, kind: TrackKind) {
        let tracks: Vec<_> = self.player.tracks_of(kind).cloned().collect();
        if tracks.is_empty() {
            self.toast(ctx, if kind == TrackKind::Sub { "No subtitles" } else { "No audio tracks" });
            return;
        }
        let cur = tracks.iter().position(|t| t.selected);
        let next = match (cur, kind) {
            (None, _) => Some(0),
            (Some(i), _) if i + 1 < tracks.len() => Some(i + 1),
            (Some(_), TrackKind::Sub) => None,
            (Some(_), _) => Some(0),
        };
        let id = next.map(|i| tracks[i].id);
        self.player.select_track(kind, id);
        let name = next.map(|i| tracks[i].label.clone()).unwrap_or_else(|| "Off".into());
        let what = if kind == TrackKind::Sub { "Subtitles" } else { "Audio" };
        self.toast(ctx, format!("{what}: {name}"));
    }

    fn adjust_sub_delay(&mut self, ctx: &egui::Context, delta: f64) {
        let d = ((self.player.sub_delay + delta) * 10.0).round() / 10.0;
        self.player.set_sub_delay(d);
        self.toast(ctx, format!("Subtitle delay {d:+.1}s"));
    }

    // --- input --------------------------------------------------------------

    fn handle_input(&mut self, ctx: &egui::Context) {
        let events = ctx.input(|i| i.events.clone());
        for ev in events {
            match ev {
                Event::Key { key, pressed: true, modifiers, .. } => self.on_key(ctx, key, modifiers),
                Event::Paste(text) => {
                    let text = text.trim().trim_matches('"').to_string();
                    if !text.is_empty() {
                        self.player.open_paths(&[text]);
                    }
                }
                Event::MouseWheel { unit, delta, .. } if self.menu.is_none() && self.player.has_media() => {
                    let steps = match unit {
                        MouseWheelUnit::Point => {
                            self.wheel_accum += delta.y;
                            let s = (self.wheel_accum / 40.0).trunc();
                            self.wheel_accum -= s * 40.0;
                            s
                        }
                        _ => delta.y.signum() * delta.y.abs().ceil(),
                    };
                    if steps != 0.0 {
                        self.change_volume(ctx, steps as f64 * 5.0);
                    }
                }
                _ => {}
            }
        }

        let dropped: Vec<String> = ctx.input(|i| {
            i.raw.dropped_files.iter().map(|f| f.path().to_string_lossy().into_owned()).filter(|p| !p.is_empty()).collect()
        });
        if !dropped.is_empty() {
            let only_subs = dropped.iter().all(|p| is_subtitle(p));
            self.player.open_paths(&dropped);
            if only_subs && self.player.has_media() {
                self.toast(ctx, "Subtitles added");
            }
        }
    }

    fn on_key(&mut self, ctx: &egui::Context, key: Key, m: Modifiers) {
        let p = &mut self.player;
        if m.command {
            match key {
                Key::O => self.open_dialog(),
                Key::W | Key::Q => ctx.send_viewport_cmd(ViewportCommand::Close),
                _ => {}
            }
            return;
        }
        match key {
            Key::Space | Key::K => self.toggle_pause(ctx),
            Key::ArrowLeft => p.seek_relative(if m.shift { -1.0 } else { -5.0 }),
            Key::ArrowRight => p.seek_relative(if m.shift { 1.0 } else { 5.0 }),
            Key::J => p.seek_relative(-10.0),
            Key::L => p.seek_relative(10.0),
            Key::ArrowUp => self.change_volume(ctx, 5.0),
            Key::ArrowDown => self.change_volume(ctx, -5.0),
            Key::M => self.toggle_mute(ctx),
            Key::F | Key::F11 => Self::toggle_maximized(ctx),
            Key::P => self.toggle_pin(ctx),
            Key::S => self.cycle_track(ctx, TrackKind::Sub),
            Key::A => self.cycle_track(ctx, TrackKind::Audio),
            Key::Z => self.adjust_sub_delay(ctx, -0.1),
            Key::X => self.adjust_sub_delay(ctx, 0.1),
            Key::OpenBracket => self.step_speed(ctx, -1),
            Key::CloseBracket => self.step_speed(ctx, 1),
            Key::Backspace => self.set_speed(ctx, 1.0),
            Key::Period => p.cycle_frame(true),
            Key::Comma => p.cycle_frame(false),
            Key::PageDown | Key::N => p.mpv.cmd(&["playlist-next"]),
            Key::PageUp => p.mpv.cmd(&["playlist-prev"]),
            Key::Home => p.seek_absolute(0.0, true),
            Key::Num0 | Key::Num1 | Key::Num2 | Key::Num3 | Key::Num4 | Key::Num5 | Key::Num6 | Key::Num7
            | Key::Num8 | Key::Num9 => {
                let n = key.name().parse::<f64>().unwrap_or(0.0);
                if p.duration > 0.0 {
                    p.seek_absolute(p.duration * n / 10.0, true);
                }
            }
            Key::F1 | Key::Questionmark | Key::Slash => self.show_help = !self.show_help,
            Key::Escape => {
                if self.show_help {
                    self.show_help = false;
                } else if self.menu.is_some() {
                    self.menu = None;
                }
            }
            _ => {}
        }
    }

    // --- painting -----------------------------------------------------------

    fn paint_video(&self, ui: &Ui, rect: Rect) {
        let video = self.video.clone();
        let get_proc = self.get_proc.clone();
        let mpv = self.player.mpv.clone();
        let ctx = ui.ctx().clone();
        let callback = egui_glow::CallbackFn::new(move |info, painter| {
            let mut guard = video.lock().unwrap();
            let v = &mut *guard;
            if v.ctx.is_none() && v.error.is_none() {
                // Created lazily here, where the GL context is guaranteed current.
                let result = match &get_proc {
                    Some(gp) => {
                        let gp = gp.clone();
                        let ctx = ctx.clone();
                        RenderContext::new(&mpv, Box::new(move |name| gp(name)), move || ctx.request_repaint())
                    }
                    None => Err("No OpenGL loader available".into()),
                };
                match result {
                    Ok(rc) => v.ctx = Some(rc),
                    Err(e) => {
                        eprintln!("{e}");
                        v.error = Some(e);
                    }
                }
            }
            if let Some(rc) = &v.ctx {
                let gl = painter.gl();
                let fbo = unsafe { gl.get_parameter_i32(glow::DRAW_FRAMEBUFFER_BINDING) };
                let [w, h] = info.screen_size_px;
                // mpv's intermediate passes expect default GL state, not egui's.
                unsafe {
                    gl.disable(glow::SCISSOR_TEST);
                    gl.disable(glow::BLEND);
                    gl.bind_vertex_array(None);
                    gl.bind_buffer(glow::ARRAY_BUFFER, None);
                    gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, None);
                    gl.use_program(None);
                    gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
                    gl.active_texture(glow::TEXTURE0);
                    gl.bind_texture(glow::TEXTURE_2D, None);
                }
                rc.wants_frame();
                match v.hdr.as_ref().filter(|_| v.hdr_frame.is_some()) {
                    // As PQ, the right way up for compositing like the window.
                    Some(out) => {
                        let (target, format) = out.video_target();
                        rc.render(target, w as i32, h as i32, true, format);
                    }
                    None => rc.render(fbo, w as i32, h as i32, fbo == 0, 0),
                }
                if std::mem::take(&mut v.sample_request) && v.sampler_error.is_none() {
                    if v.sampler.is_none() {
                        match unsafe { Sampler::new(gl) } {
                            Ok(s) => v.sampler = Some(s),
                            Err(e) => {
                                eprintln!("Can't sample frames for colour: {e}");
                                v.sampler_error = Some(e);
                            }
                        }
                    }
                    let source = match v.hdr.as_ref().filter(|_| v.hdr_frame.is_some()) {
                        Some(out) => (out.video_target().0 as u32, true),
                        None => (fbo as u32, false),
                    };
                    if let Some(s) = &mut v.sampler {
                        unsafe { s.start(gl, source.0, w as i32, h as i32, source.1) };
                    }
                }
                // A frame grabbed a frame or two ago, read back by now.
                if let Some(s) = &mut v.sampler
                    && let Some(sample) = unsafe { s.poll(gl) }
                {
                    v.sample = Some(sample);
                }
                // mpv leaves its own GL state behind; put back what egui relies on.
                unsafe {
                    let target = std::num::NonZeroU32::new(fbo as u32).map(glow::NativeFramebuffer);
                    gl.bind_framebuffer(glow::FRAMEBUFFER, target);
                    gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, None);
                    gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
                    gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
                    gl.active_texture(glow::TEXTURE0);
                    gl.bind_texture(glow::TEXTURE_2D, None);
                    gl.bind_vertex_array(None);
                    gl.bind_buffer(glow::ARRAY_BUFFER, None);
                }
            }
        });
        ui.painter().add(egui::PaintCallback { rect, callback: Arc::new(callback) });
    }

    /// HDR video on an HDR screen goes out as HDR (see `hdr`); everything
    /// else, SDR video on any screen included, through the window as before.
    fn update_hdr(&mut self) {
        let mut v = self.video.lock().unwrap();
        let usable = self.player.hdr && self.player.has_video() && v.ctx.is_some() && v.hdr_error.is_none();
        let want = if usable { hdr::wanted() } else { None };
        if want != self.hdr_target {
            for (name, value) in hdr::mpv_target(want) {
                self.player.mpv.set_str(name, &value);
            }
            self.hdr_target = want;
        }
        v.hdr_frame = want;
    }

    /// Painted before anything else: on HDR frames, sends egui's drawing to
    /// the HDR compositor instead of the window.
    fn begin_frame(&self, ui: &Ui, rect: Rect) {
        let video = self.video.clone();
        let get_proc = self.get_proc.clone();
        let callback = egui_glow::CallbackFn::new(move |info, painter| {
            let mut guard = video.lock().unwrap();
            let v = &mut *guard;
            if v.hdr_frame.is_none() {
                return;
            }
            let gl = painter.gl();
            let size = info.screen_size_px;
            // Minimised: nothing to show, and nothing wrong either.
            if size.contains(&0) {
                v.hdr_frame = None;
                return;
            }
            if v.hdr.is_none() {
                let made = match &get_proc {
                    Some(gp) => hdr::Output::new(gl, gp.as_ref(), size),
                    None => Err("no OpenGL loader".into()),
                };
                match made {
                    Ok(out) => v.hdr = Some(out),
                    Err(e) => {
                        eprintln!("HDR output unavailable, staying SDR: {e}");
                        v.hdr_error = Some(e);
                        v.hdr_frame = None;
                        return;
                    }
                }
            }
            if let Some(out) = &mut v.hdr
                && let Err(e) = unsafe { out.begin(gl, size) }
            {
                eprintln!("HDR output failed, back to SDR: {e}");
                v.hdr_error = Some(e);
                v.hdr_frame = None;
                unsafe { gl.bind_framebuffer(glow::FRAMEBUFFER, None) };
            }
        });
        ui.painter().add(egui::PaintCallback { rect, callback: Arc::new(callback) });
    }

    /// Painted after everything else: on HDR frames, composites the video and
    /// the UI and presents them; otherwise makes sure the window's own
    /// surface is what shows.
    fn end_frame(&self, ctx: &egui::Context, rect: Rect) {
        let video = self.video.clone();
        let callback = egui_glow::CallbackFn::new(move |_info, painter| {
            let mut guard = video.lock().unwrap();
            let v = &mut *guard;
            let Some(out) = &mut v.hdr else { return };
            let Some(display) = v.hdr_frame else {
                out.hide();
                return;
            };
            if let Err(e) = unsafe { out.present(painter.gl(), display) } {
                eprintln!("HDR output failed, back to SDR: {e}");
                out.hide();
                v.hdr_error = Some(e);
            }
        });
        ctx.layer_painter(egui::LayerId::debug()).add(egui::PaintCallback { rect, callback: Arc::new(callback) });
    }

    /// Samples the picture now and then, and moves the palette towards
    /// what it finds; see `accent`.
    fn update_colour(&mut self, ctx: &egui::Context, now: f64) {
        let loading = self.player.loading;
        let new_file = loading && !self.was_loading;
        if self.was_loading && !loading {
            self.loaded_at = now;
        }
        self.was_loading = loading;
        // mpv reports the picture's size only once the first frame is decoded,
        // so a file that has just loaded counts as still loading for a moment
        // before it's taken for one without a picture.
        let showing = if !self.player.has_media() {
            Showing::Nothing
        } else if loading {
            Showing::Loading
        } else if self.player.has_video() {
            Showing::Video
        } else if now - self.loaded_at < 1.5 {
            Showing::Loading
        } else {
            Showing::Nothing
        };
        let sample = {
            let mut v = self.video.lock().unwrap();
            if new_file {
                // A frame of the last file still on its way isn't this one's.
                self.accent.new_file();
                v.sample_request = false;
                v.sample = None;
            }
            if self.accent.want_sample(now, showing, self.player.time_pos) {
                v.sample_request = true;
                ctx.request_repaint();
            }
            // Keep frames coming while a grab is read back, even when paused.
            let grabbing = v.sampler.as_ref().is_some_and(Sampler::busy);
            (v.sample.take(), grabbing)
        };
        let (sample, grabbing) = sample;
        if let Some(s) = sample {
            self.accent.analyse(s);
        }
        let (palette, changing) = self.accent.palette(now);
        theme::set(ctx, palette);
        if changing || grabbing {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }
    }

    /// The empty window: the play shape on a soft glow, what to do, the ways
    /// in, and (until it is) the offer to become the default player.
    fn paint_empty_state(&mut self, ui: &mut Ui, screen: Rect, hovered: bool) {
        let c = theme::pal();
        let p = ui.painter().clone();
        p.rect_filled(screen, 0.0, c.surface);

        let small = screen.height() < 330.0 || screen.width() < 440.0;
        let r = if small { 32.0 } else { 76.0 };
        let (head, sub) = if small { (17.0, 13.0) } else { (32.0, 15.0) };
        let block = 2.0 * r + if small { 16.0 + head * 1.3 + 4.0 + sub } else { 28.0 + head * 1.25 + 8.0 + sub + 28.0 + 48.0 };
        let center = pos2(screen.center().x, screen.center().y - block / 2.0 + r - if small { 0.0 } else { 16.0 });
        widgets::radial_glow(&p, center + vec2(0.0, r), vec2(screen.width() * 0.5, screen.height() * 0.55), c.primary_container.gamma_multiply(0.38));

        // On hover the shape turns a little, as the expressive shapes do.
        let lift = ui.ctx().animate_bool_with_time(Id::unique("empty-hover"), hovered, 0.35);
        widgets::polar_shape(&p, center, c.primary_container, widgets::scallop(r * (1.0 + 0.03 * lift), 12.0, 0.055, lift * 0.26));
        icons::paint(&p, Icon::Play, Rect::from_center_size(center + vec2(r * 0.05, 0.0), Vec2::splat(r * 0.95)), c.on_primary_container);

        let mut y = center.y + r + if small { 16.0 } else { 28.0 };
        p.text(pos2(center.x, y), Align2::CENTER_TOP, "Drop a video to start", FontId::new(head, theme::semibold()), c.on_surface);
        y += head * if small { 1.3 } else { 1.25 } + if small { 4.0 } else { 8.0 };
        let hint = if small { "or click to browse" } else { "or click anywhere to browse" };
        p.text(pos2(center.x, y), Align2::CENTER_TOP, hint, FontId::proportional(sub), c.on_surface_variant);
        y += sub * 1.3;

        if !small {
            y += 24.0;
            let open = widgets::button_size(&p, ButtonKind::Filled, Some(Icon::Folder), "Open file", "Ctrl+O");
            let keys = widgets::button_size(&p, ButtonKind::Tonal, Some(Icon::Keyboard), "Shortcuts", "");
            let mut x = center.x - (open.x + 8.0 + keys.x) / 2.0;
            let r1 = Rect::from_min_size(pos2(x, y), open);
            x += open.x + 8.0;
            let r2 = Rect::from_min_size(pos2(x, y), keys);
            if widgets::button(ui, r1, ButtonKind::Filled, Some(Icon::Folder), "Open file", "Ctrl+O", Id::unique("empty-open")).clicked() {
                self.open_dialog();
            }
            if widgets::button(ui, r2, ButtonKind::Tonal, Some(Icon::Keyboard), "Shortcuts", "", Id::unique("empty-keys")).clicked() {
                self.show_help = true;
            }
            y += open.y + 16.0;
        }
        if let Some(err) = &self.player.last_error {
            let text = format!("Couldn't play that file: {}", ellipsize(err, 60));
            let g = p.layout_no_wrap(text, FontId::proportional(13.0), c.on_surface_variant);
            let w = g.size().x + 26.0;
            let x = center.x - w / 2.0;
            icons::paint(&p, Icon::Error, Rect::from_center_size(pos2(x + 9.0, y + 9.0), Vec2::splat(18.0)), Color32::from_rgb(0xff, 0xb4, 0xab));
            p.galley(pos2(x + 26.0, y + 9.0 - g.size().y / 2.0), g, c.on_surface_variant);
        }

        if self.is_default_player == Some(false) && !small {
            let text = p.layout_no_wrap("Make Open Preview your default video player".into(), FontId::proportional(14.0), c.on_surface_variant);
            let link = widgets::button_size(&p, ButtonKind::Text, None, "Open settings", "");
            let card_w = 16.0 + 22.0 + 12.0 + text.size().x + 8.0 + link.x + 8.0;
            let card = Rect::from_center_size(pos2(center.x, screen.bottom() - 20.0 - 28.0), vec2(card_w, 56.0));
            if card.width() < screen.width() - 16.0 {
                p.rect_filled(card, 20.0, c.container);
                icons::paint(&p, Icon::Star, Rect::from_center_size(pos2(card.left() + 16.0 + 11.0, card.center().y), Vec2::splat(22.0)), c.tertiary);
                p.galley(pos2(card.left() + 50.0, card.center().y - text.size().y / 2.0), text, c.on_surface_variant);
                let lr = Rect::from_min_size(pos2(card.right() - 8.0 - link.x, card.center().y - link.y / 2.0), link);
                if widgets::button(ui, lr, ButtonKind::Text, None, "Open settings", "", Id::unique("make-default")).clicked() {
                    platform::open_default_apps_settings();
                }
            }
        }
    }

    /// What the title bar says after the title: the picture's size and HDR.
    fn video_label(&self) -> Option<String> {
        let (w, h) = self.player.video_size?;
        let size = match (w, h) {
            (w, h) if h >= 2000 || w >= 3800 => "4K".to_string(),
            (w, h) if h >= 1400 || w >= 2500 => "1440p".to_string(),
            (w, h) if h >= 1000 || w >= 1900 => "1080p".to_string(),
            (w, h) if h >= 700 || w >= 1260 => "720p".to_string(),
            (_, h) => format!("{h}p"),
        };
        Some(if self.player.hdr { format!("{size} · HDR") } else { size })
    }

    /// The title on the left, the window controls on the right, over a
    /// gradient so the video still shows through. The empty screen has
    /// nothing under the bar to fade, so it has no gradient.
    fn top_bar(&mut self, ui: &mut Ui, ctx: &egui::Context, screen: Rect) {
        let c = theme::pal();
        let width = screen.width();
        let maximized = Self::is_maximized(ctx);
        let p = ui.painter().clone();
        let bar = Rect::from_min_size(screen.min, vec2(width, TOP_BAR_H));
        self.top_rect = bar;
        if self.player.has_media() {
            widgets::vertical_gradient(&p, Rect::from_min_size(screen.min, vec2(width, 120.0)), 0.78, 0.0);
        }

        // Window controls, right to left: close, maximise, minimise, then
        // the pin, set apart.
        let tiny = width < 360.0;
        let mut x = bar.right() - CHROME_INSET;
        let mut place = |w: f32| {
            x -= w;
            Rect::from_min_size(pos2(x, bar.top() + CHROME_INSET), vec2(w, CONTROL_H))
        };
        if widgets::window_control(ui, place(CONTROL_W), WindowGlyph::Close, Id::unique("close"), "").clicked() {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        if !tiny {
            let glyph = if maximized { WindowGlyph::Restore } else { WindowGlyph::Maximize };
            if widgets::window_control(ui, place(CONTROL_W), glyph, Id::unique("max"), "").clicked() {
                Self::toggle_maximized(ctx);
            }
            if widgets::window_control(ui, place(CONTROL_W), WindowGlyph::Minimize, Id::unique("min"), "").clicked() {
                ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
            }
        }
        let sep = place(13.0);
        p.rect_filled(Rect::from_center_size(sep.center(), vec2(1.0, 16.0)), 0.0, c.on_surface.gamma_multiply(0.22));
        let pin_tip = if self.pinned { "Unpin (P)" } else { "Keep on top (P)" };
        let pin = place(CONTROL_W);
        if widgets::window_control(ui, pin, WindowGlyph::Pin { on: self.pinned }, Id::unique("pin"), pin_tip).clicked() {
            self.toggle_pin(ctx);
        }

        // Leading, in line with the seek bar's start, and ellipsed short of
        // the controls rather than running under them.
        let left = bar.left() + 16.0;
        let has_media = self.player.has_media();
        let meta = if has_media { self.video_label() } else { None };
        let meta_galley = meta.map(|m| p.layout_no_wrap(m, FontId::new(12.0, theme::semibold()), c.on_surface_variant));
        let meta_w = meta_galley.as_ref().map_or(0.0, |g| g.size().x + 16.0 + 10.0);
        let mut max_w = pin.left() - 12.0 - left;
        let show_meta = max_w - meta_w > 120.0;
        if show_meta {
            max_w -= meta_w;
        }
        if max_w > 40.0 {
            let title = if has_media && !self.player.title.is_empty() { self.player.title.as_str() } else { "Open Preview" };
            let color = if has_media { c.on_surface } else { c.on_surface_variant };
            let mut job = LayoutJob::simple_singleline(title.to_string(), FontId::proportional(15.0), color);
            job.wrap = TextWrapping { max_width: max_w, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
            let galley = p.layout_job(job);
            let cy = pin.center().y;
            let title_right = left + galley.size().x;
            if has_media {
                p.galley(pos2(left, cy - galley.size().y / 2.0 + 1.0), galley.clone(), c.scrim.gamma_multiply(0.5));
            }
            p.galley(pos2(left, cy - galley.size().y / 2.0), galley, color);
            if let (true, Some(g)) = (show_meta, meta_galley) {
                let chip = Rect::from_min_size(pos2(title_right + 10.0, cy - 11.0), vec2(g.size().x + 16.0, 22.0));
                p.rect_filled(chip, 8.0, c.container_highest.gamma_multiply(0.62));
                p.galley(chip.center() - g.size() / 2.0, g, c.on_surface_variant);
            }
        }
    }

    fn bottom_bar(&mut self, ui: &mut Ui, ctx: &egui::Context, screen: Rect) {
        let c = theme::pal();
        let width = screen.width();
        let p = ui.painter().clone();
        widgets::vertical_gradient(&p, Rect::from_min_max(pos2(screen.left(), screen.bottom() - 190.0), screen.max), 0.0, 0.92);

        // 16px sides; the seek bar spans the window above a row of 48px
        // buttons with no containers of their own. Small windows (picture in
        // picture) get a tighter row, so the bar stays clear of the title
        // bar's buttons and the row of the time readout.
        let compact = width < 420.0 || screen.height() < 260.0;
        let btn = if compact { 40.0 } else { 48.0 };
        let gap = 2.0;
        let one = btn + gap;
        let side = if compact { 8.0 } else { 16.0 };
        let row_y = screen.bottom() - side - btn / 2.0;
        let seek_y = (row_y - btn / 2.0 - if compact { 14.0 } else { 22.0 }).max(screen.top() + TOP_BAR_H + 16.0);
        let seek_rect = Rect::from_min_max(pos2(screen.left() + 24.0, seek_y - 16.0), pos2(screen.right() - 24.0, seek_y + 16.0));
        self.bottom_rect = Rect::from_min_max(pos2(screen.left(), seek_rect.top() - 16.0), screen.max);

        let player = &self.player;
        let playing = !player.paused && !player.eof;
        let seek = SeekBar { position: player.time_pos, duration: player.duration, chapters: &player.chapters, playing };
        if player.duration > 0.0 {
            let now = ctx.input(|i| i.time);
            match seek.show(ui, seek_rect, Id::unique("seek")) {
                SeekEvent::Scrub(t) => {
                    let moved = self.scrubbing.is_none_or(|prev| (prev - t).abs() > 0.01);
                    self.scrubbing = Some(t);
                    if moved && now - self.last_scrub_sent > 0.06 {
                        self.player.seek_absolute(t, false);
                        self.last_scrub_sent = now;
                    }
                }
                SeekEvent::Commit(t) => {
                    self.scrubbing = None;
                    self.player.seek_absolute(t, true);
                }
                SeekEvent::None => self.scrubbing = None,
            }
        }

        // Play, the current time and maximize always show. The rest come in
        // by priority while they fit, measured from the real widths rather
        // than fixed breakpoints, and the menus left out go under "More".
        let play_w = if compact { 56.0 } else { 72.0 };
        let vol_w = 140.0;
        let bold = FontId::new(14.0, theme::semibold());
        let regular = FontId::proportional(14.0);
        let measure = |text: String, font: &FontId| p.layout_no_wrap(text, font.clone(), c.on_surface).size().x;
        // The longest time this file shows, in its widest digit, so the row
        // doesn't reshuffle as the clock ticks.
        let widest = ('0'..='9').max_by(|a, b| measure(a.to_string(), &bold).total_cmp(&measure(b.to_string(), &bold))).unwrap_or('0');
        let longest = format_time(self.player.duration.max(self.player.time_pos)).replace(|c: char| c.is_ascii_digit(), &widest.to_string());
        let sign = if self.settings.show_remaining { "-" } else { "" };
        let room = width - 2.0 * side - (play_w + gap) - (12.0 + measure(format!("{sign}{longest}"), &bold) + 8.0) - btn;
        // In order of priority. The volume slider, when it fits, takes the
        // mute button's place: its icon mutes.
        let mut wanted = vec![(Slot::Mute, one), (Slot::Subs, one), (Slot::Speed, 64.0 + gap)];
        if self.player.tracks_of(TrackKind::Audio).count() > 0 {
            wanted.push((Slot::Audio, one));
        }
        if self.player.playlist_count > 1 {
            wanted.push((Slot::Playlist, 2.0 * one));
        }
        wanted.extend([(Slot::Volume, vol_w + 8.0 - one), (Slot::Skip, 2.0 * one)]);
        if self.player.duration > 0.0 {
            wanted.push((Slot::Duration, measure(format!(" / {longest}"), &regular) + 4.0));
        }
        wanted.push((Slot::Help, one));
        // Greedy, so a narrow item still comes in after a wide one didn't fit.
        let fit = |mut left: f32| -> Vec<Slot> {
            wanted
                .iter()
                .filter(|&&(_, w)| {
                    let fits = w <= left;
                    if fits {
                        left -= w;
                    }
                    fits
                })
                .map(|&(slot, _)| slot)
                .collect()
        };
        let left_out = |shown: &[Slot]| -> Vec<Slot> {
            wanted.iter().map(|&(slot, _)| slot).filter(|slot| slot.in_more() && !shown.contains(slot)).collect()
        };
        let mut shown = fit(room);
        if !left_out(&shown).is_empty() {
            // Room for "More" first; with none, the menus stay on the keyboard
            // rather than have the button cover the time.
            shown = if room >= one { fit(room - one) } else { Vec::new() };
        }
        self.more = if room >= one { left_out(&shown) } else { Vec::new() };
        if self.more.is_empty() && matches!(self.menu, Some((Menu::More, _))) {
            self.menu = None;
        }
        let show = |slot: Slot| shown.contains(&slot);

        let mut x = screen.left() + side;
        let mut next = |w: f32| {
            let r = Rect::from_min_size(pos2(x, row_y - btn / 2.0), vec2(w, btn));
            x += w + gap;
            r
        };

        if show(Slot::Playlist) && widgets::icon_button(ui, next(btn), Icon::Prev, Id::unique("prev"), "Previous (PgUp)").clicked() {
            self.player.mpv.cmd(&["playlist-prev"]);
        }
        let play_icon = if self.player.eof {
            Icon::Replay
        } else if self.player.paused {
            Icon::Play
        } else {
            Icon::Pause
        };
        let round = ctx.animate_bool_with_time(Id::unique("play-round"), self.player.paused || self.player.eof, 0.25);
        if widgets::play_button(ui, next(play_w), play_icon, Id::unique("play"), round).clicked() {
            self.toggle_pause(ctx);
        }
        if show(Slot::Playlist) && widgets::icon_button(ui, next(btn), Icon::Next, Id::unique("next"), "Next (PgDn)").clicked() {
            self.player.mpv.cmd(&["playlist-next"]);
        }
        if show(Slot::Skip) {
            if widgets::icon_button(ui, next(btn), Icon::Back10, Id::unique("back10"), "Back 10s (J)").clicked() {
                self.player.seek_relative(-10.0);
            }
            if widgets::icon_button(ui, next(btn), Icon::Forward10, Id::unique("fwd10"), "Forward 10s (L)").clicked() {
                self.player.seek_relative(10.0);
            }
        }

        // Time readout: click toggles elapsed/remaining.
        let pos = self.scrubbing.unwrap_or(self.player.time_pos);
        let cur = if self.settings.show_remaining && self.player.duration > 0.0 {
            format!("-{}", format_time(self.player.duration - pos))
        } else {
            format_time(pos)
        };
        let shadow = c.scrim.gamma_multiply(0.45);
        let start = pos2(x + 10.0, row_y);
        p.text(start + vec2(0.0, 1.0), Align2::LEFT_CENTER, &cur, bold.clone(), shadow);
        let r1 = p.text(start, Align2::LEFT_CENTER, &cur, bold, c.on_surface);
        let mut time_rect = r1;
        if show(Slot::Duration) {
            let dur = format!(" / {}", format_time(self.player.duration));
            let at = pos2(r1.right(), row_y);
            p.text(at + vec2(0.0, 1.0), Align2::LEFT_CENTER, &dur, regular.clone(), shadow);
            let r2 = p.text(at, Align2::LEFT_CENTER, dur, regular, c.on_surface_variant);
            time_rect = time_rect.union(r2);
        }
        let time_resp = ui.interact(time_rect.expand(4.0), Id::unique("time"), Sense::click());
        if time_resp.clicked() {
            self.settings.show_remaining = !self.settings.show_remaining;
        }

        // Right cluster, laid out right-to-left.
        let mut rx = screen.right() - side;
        let mut prev = |w: f32| {
            rx -= w;
            let r = Rect::from_min_size(pos2(rx, row_y - btn / 2.0), vec2(w, btn));
            rx -= gap;
            r
        };
        let maximized = Self::is_maximized(ctx);
        let (max_icon, max_tip) = if maximized { (Icon::FullscreenExit, "Restore (F)") } else { (Icon::Fullscreen, "Maximize (F)") };
        if widgets::icon_button(ui, prev(btn), max_icon, Id::unique("maximize"), max_tip).clicked() {
            Self::toggle_maximized(ctx);
        }
        let open_menu = self.menu.map(|(m, _)| m);
        let menu_btn = |r: Rect, menu: Menu, resp: egui::Response, current: &mut Option<(Menu, Rect)>| {
            if resp.clicked() {
                *current = match current {
                    Some((m, _)) if *m == menu => None,
                    _ => Some((menu, r)),
                };
            }
            if let Some((m, anchor)) = current
                && *m == menu
            {
                *anchor = r;
            }
        };
        if !self.more.is_empty() {
            let r = prev(btn);
            // Owns its own menu and those of the buttons it stands in for, so
            // one opened from it stays anchored here.
            let owned = |m: Menu| m == Menu::More || Slot::of(m).is_some_and(|slot| self.more.contains(&slot));
            let resp = widgets::icon_button_ex(ui, r, Icon::More, Id::unique("more"), "More", false, open_menu.is_some_and(owned));
            if resp.clicked() {
                self.menu = match self.menu {
                    Some((m, _)) if owned(m) => None,
                    _ => Some((Menu::More, r)),
                };
            }
            if let Some((m, anchor)) = &mut self.menu
                && owned(*m)
            {
                *anchor = r;
            }
        }
        if show(Slot::Help) && widgets::icon_button(ui, prev(btn), Icon::Keyboard, Id::unique("help"), "Shortcuts (F1)").clicked() {
            self.show_help = !self.show_help;
        }
        if show(Slot::Speed) {
            let r = prev(64.0);
            let resp = widgets::text_button(ui, r, &speed_label(self.player.speed), Id::unique("speed"), open_menu == Some(Menu::Speed));
            menu_btn(r, Menu::Speed, resp, &mut self.menu);
        }
        if show(Slot::Audio) {
            let r = prev(btn);
            let resp = widgets::icon_button_ex(ui, r, Icon::Audio, Id::unique("audio"), "Audio track (A)", false, open_menu == Some(Menu::Audio));
            menu_btn(r, Menu::Audio, resp, &mut self.menu);
        }
        if show(Slot::Subs) {
            let r = prev(btn);
            let on = self.player.tracks_of(TrackKind::Sub).any(|t| t.selected);
            let resp = widgets::icon_button_ex(ui, r, Icon::Subtitles, Id::unique("subs"), "Subtitles (S)", on, open_menu == Some(Menu::Subtitles));
            menu_btn(r, Menu::Subtitles, resp, &mut self.menu);
        }
        let vol_icon = widgets::volume_icon(self.player.volume, self.player.muted);
        if show(Slot::Volume) {
            let r = prev(vol_w).translate(vec2(-6.0, 0.0));
            let shown = if self.player.muted { 0.0 } else { self.player.volume };
            match widgets::volume_slider(ui, r, Id::unique("volume"), shown, 100.0_f64.max(shown), vol_icon) {
                SliderEvent::Value(v) => {
                    self.player.set_volume(v);
                    self.settings.volume = v;
                    self.settings.muted = false;
                    if self.player.muted {
                        self.player.set_muted(false);
                    }
                }
                SliderEvent::IconClicked => self.toggle_mute(ctx),
                SliderEvent::None => {}
            }
        } else if show(Slot::Mute) && widgets::icon_button(ui, prev(btn), vol_icon, Id::unique("mute"), "Mute (M)").clicked() {
            self.toggle_mute(ctx);
        }
    }

    fn show_menu(&mut self, ctx: &egui::Context, screen: Rect) {
        let Some((menu, anchor)) = self.menu else { return };
        // Above the seek bar, its right edge a little past the button's.
        let bottom = anchor.top() - 44.0;
        let pos = pos2((anchor.right() + 40.0).min(screen.right() - 8.0), bottom);
        let max_h = (bottom - screen.top() - 16.0).max(80.0);
        let mut close = false;
        let mut want_sub_file = false;
        let mut open: Option<Menu> = None;
        let mut toggle_help = false;
        let last_size = self.menu_size;

        // One area per menu: a bottom-anchored area is placed using the size it
        // had last frame, so sharing one between menus of different heights
        // placed each new menu by the previous one's size and cut it off.
        let area = Area::new(Id::unique(("menu-panel", menu as u8)))
            .order(Order::Foreground)
            .fixed_pos(pos)
            .pivot(Align2::RIGHT_BOTTOM)
            .constrain_to(screen.shrink(6.0))
            .fade_in(false)
            .show(ctx, |ui| {
                let c = theme::pal();
                let w: f32 = if menu == Menu::Speed { 340.0 } else { 296.0 };
                let w = w.min(screen.width() - 24.0);
                ui.set_width(w);
                if let Some(size) = last_size {
                    let r = Rect::from_min_size(ui.max_rect().min, size);
                    ui.painter().add(Shadow { offset: [0, 10], blur: 28, spread: 0, color: c.scrim.gamma_multiply(0.55) }.as_shape(r, CornerRadius::same(20)));
                }
                ui.spacing_mut().item_spacing.y = 2.0;
                ScrollArea::vertical().max_height(max_h).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let player = &mut self.player;
                    match menu {
                        Menu::Subtitles => {
                            widgets::menu_group(ui, GroupPos::First, |ui| {
                                widgets::menu_header(ui, "Subtitles");
                                let any = player.tracks_of(TrackKind::Sub).any(|t| t.selected);
                                if widgets::menu_row(ui, Some(Icon::SubtitlesOff), "Off", "", !any).clicked() {
                                    player.select_track(TrackKind::Sub, None);
                                }
                                let subs: Vec<_> = player.tracks_of(TrackKind::Sub).cloned().collect();
                                for t in subs {
                                    if widgets::menu_row(ui, Some(Icon::Translate), &t.label, &t.detail, t.selected).clicked() {
                                        player.select_track(TrackKind::Sub, Some(t.id));
                                    }
                                }
                            });
                            widgets::menu_group(ui, GroupPos::Middle, |ui| {
                                let scale = format!("{:.0}%", self.settings.sub_scale * 100.0);
                                let d = widgets::menu_stepper(ui, Icon::TextSize, "Size", &scale);
                                if d != 0 {
                                    let s = ((self.settings.sub_scale + d as f64 * 0.1) * 10.0).round() / 10.0;
                                    self.settings.sub_scale = s.clamp(0.3, 3.0);
                                }
                                let delay = format!("{:+.1} s", player.sub_delay);
                                let d = widgets::menu_stepper(ui, Icon::Timer, "Delay", &delay);
                                if d != 0 {
                                    player.set_sub_delay(((player.sub_delay + d as f64 * 0.1) * 10.0).round() / 10.0);
                                }
                            });
                            widgets::menu_group(ui, GroupPos::Last, |ui| {
                                if widgets::menu_row(ui, Some(Icon::AddFile), "Add subtitle file…", "", false).clicked() {
                                    want_sub_file = true;
                                }
                            });
                        }
                        Menu::Audio => {
                            widgets::menu_group(ui, GroupPos::Only, |ui| {
                                widgets::menu_header(ui, "Audio track");
                                let tracks: Vec<_> = player.tracks_of(TrackKind::Audio).cloned().collect();
                                for t in tracks {
                                    if widgets::menu_row(ui, Some(Icon::Audio), &t.label, &t.detail, t.selected).clicked() {
                                        player.select_track(TrackKind::Audio, Some(t.id));
                                        close = true;
                                    }
                                }
                            });
                        }
                        Menu::More => {
                            // A row per control left out of the row, showing
                            // its current setting; menus open in place of this one.
                            widgets::menu_group(ui, GroupPos::Only, |ui| {
                                for &slot in &self.more {
                                    let current = |kind| {
                                        player.tracks_of(kind).find(|t| t.selected).map_or("Off".to_string(), |t| ellipsize(&t.label, 22))
                                    };
                                    let (icon, label, detail, target) = match slot {
                                        Slot::Subs => (Icon::Subtitles, "Subtitles", current(TrackKind::Sub), Some(Menu::Subtitles)),
                                        Slot::Audio => (Icon::Audio, "Audio track", current(TrackKind::Audio), Some(Menu::Audio)),
                                        Slot::Speed => (Icon::Timer, "Playback speed", speed_label(player.speed), Some(Menu::Speed)),
                                        Slot::Help => (Icon::Keyboard, "Keyboard shortcuts", "F1".to_string(), None),
                                        _ => continue,
                                    };
                                    if widgets::menu_row(ui, Some(icon), label, &detail, false).clicked() {
                                        match target {
                                            Some(menu) => open = Some(menu),
                                            None => {
                                                toggle_help = true;
                                                close = true;
                                            }
                                        }
                                    }
                                }
                            });
                        }
                        Menu::Speed => {
                            widgets::menu_group(ui, GroupPos::Only, |ui| {
                                widgets::menu_header(ui, "Playback speed");
                                let labels: Vec<String> = QUICK_SPEEDS.iter().map(|&s| speed_label(s)).collect();
                                let selected = QUICK_SPEEDS.iter().position(|s| (player.speed - s).abs() < 1e-3);
                                if let Some(i) = widgets::segmented(ui, &labels, selected, Id::unique("speed-choices")) {
                                    player.set_speed(QUICK_SPEEDS[i]);
                                    close = true;
                                }
                                let detail = if selected.is_none() { format!("Now {}", speed_label(player.speed)) } else { "Backspace".to_string() };
                                if widgets::menu_row(ui, Some(Icon::Reset), "Normal speed", &detail, false).clicked() {
                                    player.set_speed(1.0);
                                    close = true;
                                }
                            });
                        }
                    }
                });
            });

        let menu_rect = area.response.rect;
        // Whenever the content's size changes (a track list arriving, a
        // different menu), draw again so it's placed by its real size, even
        // while paused and nothing else is asking for frames.
        if self.menu_size != Some(menu_rect.size()) {
            self.menu_size = Some(menu_rect.size());
            ctx.request_repaint();
        }
        let clicked_outside = ctx.input(|i| {
            i.pointer.any_pressed()
                && i.pointer.interact_pos().is_some_and(|p| !menu_rect.contains(p) && !anchor.contains(p))
        });
        if close || clicked_outside {
            self.menu = None;
        }
        if let Some(menu) = open {
            self.menu = Some((menu, anchor));
        }
        if toggle_help {
            self.show_help = !self.show_help;
        }
        if want_sub_file {
            self.menu = None;
            self.add_subtitle_dialog(ctx);
        }
    }

    /// While paused, a large play shape over the picture: it pops in as the
    /// video stops and swells away as it starts again. Shown with the
    /// controls, and for a moment after a pause from the keyboard.
    fn paint_paused(&self, ui: &Ui, screen: Rect, now: f64, chrome: f32) {
        let ctx = ui.ctx();
        let paused = self.player.paused || self.player.eof;
        let t = ctx.animate_bool_with_time(Id::unique("paused-shape"), paused && self.player.has_media(), 0.22);
        if t <= 0.001 || self.player.loading || self.player.buffering {
            return;
        }
        let recent = self.flash.map_or(0.0, |(_, t0)| (1.0 - ((now - t0) as f32 - 0.8).max(0.0) / 0.4).clamp(0.0, 1.0));
        let alpha = t * chrome.max(recent);
        if alpha <= 0.001 {
            return;
        }
        if recent > 0.0 {
            ctx.request_repaint();
        }
        let c = theme::pal();
        let scale = if paused { 0.8 + 0.2 * t } else { 1.0 + 0.35 * (1.0 - t) };
        let base = if screen.height() < 300.0 { 36.0 } else { 58.0 };
        let r = base * scale;
        let center = screen.center();
        let p = ui.painter();
        widgets::polar_shape(p, center, c.primary_container.gamma_multiply(alpha * 0.94), widgets::scallop(r, 9.0, 0.07, 0.0));
        let icon = if self.player.eof { Icon::Replay } else { Icon::Play };
        let nudge = if icon == Icon::Play { r * 0.05 } else { 0.0 };
        icons::paint(p, icon, Rect::from_center_size(center + vec2(nudge, 0.0), Vec2::splat(r * 0.95)), c.on_primary_container.gamma_multiply(alpha));
    }

    fn paint_osd(&mut self, ui: &Ui, screen: Rect, now: f64) {
        let p = ui.painter();
        const LIFE: f64 = 1.4;
        let fade = |age: f64| (((LIFE - age) / 0.3).min(age / 0.08)).clamp(0.0, 1.0) as f32;
        let y = screen.top() + if screen.height() < 260.0 { 12.0 } else { 56.0 };
        if let Some(t0) = self.volume_osd {
            let age = now - t0;
            if age < LIFE {
                widgets::volume_pill(p, pos2(screen.center().x, y), self.player.volume, self.player.muted, fade(age));
                ui.ctx().request_repaint();
            } else {
                self.volume_osd = None;
            }
        }
        if let Some((text, t0)) = &self.toast {
            let age = now - t0;
            if age < LIFE {
                let y = if self.volume_osd.is_some() { y + 64.0 } else { y };
                widgets::pill(p, pos2(screen.center().x, y), Align2::CENTER_TOP, None, text, fade(age));
                ui.ctx().request_repaint();
            } else {
                self.toast = None;
            }
        }
        if self.player.buffering || (self.player.loading && self.player.has_media()) {
            let size = if screen.height() < 300.0 { 56.0 } else { 76.0 };
            widgets::loading_indicator(p, screen.center(), size, now, 1.0);
            ui.ctx().request_repaint();
        }
    }

    fn paint_help(&mut self, ctx: &egui::Context, screen: Rect) {
        let shortcuts: &[(&[&str], &str)] = &[
            (&["Space", "K"], "Play / pause"),
            (&["←", "→"], "Seek 5 s · Shift 1 s"),
            (&["J", "L"], "Seek 10 s"),
            (&["0–9"], "Jump to 0–90%"),
            (&[",", "."], "Previous / next frame"),
            (&["↑", "↓"], "Volume · wheel too"),
            (&["M"], "Mute"),
            (&["S", "A"], "Cycle subtitles / audio"),
            (&["Z", "X"], "Subtitle delay −/+ 0.1 s"),
            (&["[", "]", "Bksp"], "Speed down / up / normal"),
            (&["F"], "Maximize · double-click"),
            (&["P"], "Keep on top"),
            (&["PgUp", "PgDn"], "Previous / next file"),
            (&["Ctrl+O", "Ctrl+V"], "Open file / paste a link"),
        ];
        let mut open = true;
        Area::new(Id::unique("help-panel")).order(Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
            let c = theme::pal();
            let (_, _) = ui.allocate_exact_size(screen.size(), Sense::click());
            let p = ui.painter().clone();
            p.rect_filled(screen, 0.0, c.scrim.gamma_multiply(0.62));

            let two = screen.width() >= 660.0;
            let rows = if two { shortcuts.len().div_ceil(2) } else { shortcuts.len() };
            let w = if two { 720.0_f32.min(screen.width() - 32.0) } else { 380.0_f32.min(screen.width() - 24.0) };
            let head = 58.0;
            let row_h = ((screen.height() - 24.0 - head - 48.0) / rows as f32).clamp(20.0, 34.0);
            let h = head + rows as f32 * row_h + 44.0;
            let dialog = Rect::from_center_size(screen.center(), vec2(w, h));
            p.add(Shadow { offset: [0, 16], blur: 48, spread: 0, color: c.scrim.gamma_multiply(0.6) }.as_shape(dialog, CornerRadius::same(28)));
            p.rect_filled(dialog, 28.0, c.container_high);

            let top = dialog.top() + 24.0;
            let tile = Rect::from_min_size(pos2(dialog.left() + 28.0, top), vec2(44.0, 44.0));
            p.rect_filled(tile, 14.0, c.tertiary_container);
            icons::paint(&p, Icon::Keyboard, tile.shrink(10.0), c.on_tertiary_container);
            p.text(pos2(tile.right() + 14.0, tile.center().y), Align2::LEFT_CENTER, "Keyboard shortcuts", FontId::new(22.0, theme::semibold()), c.on_surface);
            let close = Rect::from_center_size(pos2(dialog.right() - 24.0 - 20.0, tile.center().y), vec2(40.0, 40.0));
            if widgets::icon_button(ui, close, Icon::Close, Id::unique("help-close"), "").clicked() {
                open = false;
            }

            let col_w = if two { (w - 56.0 - 24.0) / 2.0 } else { w - 56.0 };
            let key_w = 150.0_f32.min(col_w * 0.45);
            for (i, (keys, what)) in shortcuts.iter().enumerate() {
                let (col, row) = if two { (i / rows, i % rows) } else { (0, i) };
                let x = dialog.left() + 28.0 + col as f32 * (col_w + 24.0);
                let y = top + head + row as f32 * row_h + row_h / 2.0;
                let mut kx = x;
                for k in keys.iter() {
                    kx += widgets::keycap(&p, pos2(kx, y), k) + 4.0;
                }
                p.text(pos2(x + key_w, y), Align2::LEFT_CENTER, *what, FontId::proportional(14.0), c.on_surface_variant);
            }
        });
        if ctx.input(|i| i.pointer.any_pressed()) {
            open = false;
        }
        self.show_help = open;
    }
}

impl eframe::App for OpenPreviewApp {
    /// Runs before every `ui`, and on its own while the window is minimized
    /// or covered, when eframe skips `ui`. mpv's wakeups still arrive then, so
    /// playback ending or pausing in the background is seen, and the screen
    /// isn't held on for a video nobody can watch.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.player.process_events();
        let playing = self.player.has_media() && !self.player.paused && !self.player.eof;
        let minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        platform::keep_awake(match (playing, self.player.has_video() && !minimized) {
            (false, _) => platform::Awake::No,
            (true, false) => platform::Awake::System,
            (true, true) => platform::Awake::Display,
        });
    }

    fn ui(&mut self, root: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = root.ctx().clone();
        let screen = root.max_rect();
        let now = ctx.input(|i| i.time);

        if !self.pending_files.is_empty() && self.video.lock().unwrap().ctx.is_some() {
            let files = std::mem::take(&mut self.pending_files);
            self.player.open_paths(&files);
        }
        if std::mem::take(&mut self.player.video_resized) {
            self.fit_pending = true;
        }
        // Held while maximised, so restoring fits the window to a video that
        // arrived meanwhile. Not while a button is down either: during a drag
        // or resize the OS owns the window, and a resize from us would fight it.
        if self.fit_pending && !Self::is_maximized(&ctx) && !ctx.input(|i| i.pointer.any_down()) {
            self.fit_pending = false;
            self.fit_window_to_video(&ctx);
        }
        let title = if self.player.has_media() && !self.player.title.is_empty() {
            format!("{} — Open Preview", self.player.title)
        } else {
            "Open Preview".to_string()
        };
        if title != self.window_title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.window_title = title;
        }

        self.handle_input(&ctx);
        self.update_colour(&ctx, now);

        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
        if focused && !self.was_focused {
            self.is_default_player = platform::is_default_video_player();
        }
        self.was_focused = focused;

        let has_media = self.player.has_media();
        let maximized = Self::is_maximized(&ctx);

        // Activity tracking for the auto-hiding chrome.
        let (hover, moved, pressed, primary_pressed, any_key) = ctx.input(|i| {
            (
                i.pointer.hover_pos(),
                i.pointer.delta() != Vec2::ZERO,
                i.pointer.any_pressed(),
                i.pointer.primary_pressed(),
                i.events.iter().any(|e| matches!(e, Event::Key { pressed: true, .. })),
            )
        });
        if moved || pressed || any_key {
            self.last_activity = now;
        }

        // Video first, so everything else draws over it. This also creates the
        // render context on the first frame, before any file is loaded.
        self.update_hdr();
        self.begin_frame(root, screen);
        self.paint_video(root, screen);
        if !self.pending_files.is_empty() {
            ctx.request_repaint();
        }

        // Edge resizing for the borderless window.
        let edge = hover.filter(|_| !maximized).and_then(|p| edge_at(p, screen, EDGE_GRIP));
        if let Some(dir) = edge {
            ctx.set_cursor_icon(resize_cursor(dir));
            if primary_pressed {
                ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
            }
        }
        if primary_pressed {
            self.press_on_edge = edge.is_some();
        }

        // The whole surface drags the window; controls registered later take priority.
        let bg = root.interact(screen, Id::unique("surface"), Sense::click_and_drag());
        if bg.drag_started() && !self.press_on_edge {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
        // Like a native title bar: double-clicking maximises, and a single
        // click on the bar does nothing. Elsewhere a click plays or pauses, so
        // a double-click there undoes the first click's toggle.
        let on_bar = bg.interact_pointer_pos().is_some_and(|p| p.y < screen.top() + TOP_BAR_H);
        if bg.double_clicked() && !self.press_on_edge {
            Self::toggle_maximized(&ctx);
            if has_media && !on_bar && !self.show_help {
                self.player.toggle_pause();
                self.flash = None;
            }
        } else if bg.clicked() && !self.press_on_edge && !self.show_help && !on_bar {
            if has_media {
                self.toggle_pause(&ctx);
            } else {
                self.open_dialog();
            }
        }

        if !has_media {
            self.paint_empty_state(root, screen, hover.is_some());
        }

        // Decide whether the chrome is visible.
        let over_controls = hover.is_some_and(|p| self.top_rect.contains(p) || self.bottom_rect.contains(p));
        let idle = now - self.last_activity;
        let show = !has_media
            || self.menu.is_some()
            || self.scrubbing.is_some()
            || (hover.is_some() && (idle < HIDE_AFTER || over_controls || self.player.paused));
        let alpha = ctx.animate_bool_with_time(Id::unique("chrome"), show, if show { 0.15 } else { 0.4 });
        // Subtitles ease up clear of the timeline while it's shown.
        let sub_lift = ctx.animate_bool_with_time_and_easing(
            Id::unique("sub-lift"),
            show && has_media,
            if show { 0.2 } else { 0.4 },
            egui::emath::easing::cubic_out,
        ) as f64;
        let sub_pos = ((100.0 - sub_lift * (11000.0 / screen.height() as f64).min(40.0)) * 10.0).round() / 10.0;
        if sub_pos != self.sub_pos {
            self.sub_pos = sub_pos;
            self.player.mpv.set_double("sub-pos", sub_pos);
        }
        // mpv sizes text subtitles to the window, `sub-font-size` at 720 px
        // tall, which in a small window shrinks them past reading. They
        // follow the window down to `MIN_SUB_SIZE` and hold there.
        let ppp = ctx.pixels_per_point() as f64;
        // (A minimised window can be 0 tall.)
        let natural = SUB_FONT_SIZE * screen.height().max(1.0) as f64 * ppp / 720.0;
        let raise = (MIN_SUB_SIZE * ppp / natural).max(1.0);
        let sub_scale = (self.settings.sub_scale * raise * 100.0).round() / 100.0;
        if sub_scale != self.sub_scale {
            self.sub_scale = sub_scale;
            self.player.mpv.set_double("sub-scale", sub_scale);
        }
        if show && has_media && hover.is_some() && !self.player.paused && !over_controls {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64((HIDE_AFTER - idle).max(0.05)));
        }
        if !show && hover.is_some() && has_media && edge.is_none() {
            ctx.set_cursor_icon(CursorIcon::None);
        }

        if has_media {
            self.paint_paused(root, screen, now, alpha);
        }
        if alpha > 0.01 {
            let mut chrome = root.new_child(UiBuilder::new().max_rect(screen).id_salt("chrome"));
            chrome.multiply_opacity(alpha);
            self.top_bar(&mut chrome, &ctx, screen);
            if has_media {
                self.bottom_bar(&mut chrome, &ctx, screen);
            } else {
                self.bottom_rect = Rect::NOTHING;
            }
        } else {
            self.top_rect = Rect::NOTHING;
            self.bottom_rect = Rect::NOTHING;
            self.menu = None;
        }
        if has_media {
            self.show_menu(&ctx, screen);
        } else {
            self.menu = None;
        }

        // Drag-and-drop hint.
        let hovering_files = ctx.input(|i| !i.raw.hovered_files.is_empty());
        if hovering_files {
            let c = theme::pal();
            let p = root.painter();
            p.rect_filled(screen, 0.0, c.scrim.gamma_multiply(0.7));
            let r = screen.shrink(12.0);
            p.rect_stroke(r, 24.0, Stroke::new(2.0, c.primary), StrokeKind::Inside);
            icons::paint(p, Icon::Folder, Rect::from_center_size(r.center() - vec2(0.0, 26.0), Vec2::splat(36.0)), c.primary);
            p.text(r.center() + vec2(0.0, 18.0), Align2::CENTER_CENTER, "Drop to play", FontId::new(18.0, theme::semibold()), c.on_surface);
        }

        self.paint_osd(root, screen, now);
        if self.show_help {
            self.paint_help(&ctx, screen);
        }

        // Audio-only files produce no video frames to drive repaints.
        if has_media && !self.player.paused && !self.player.has_video() {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
        self.end_frame(&ctx, screen);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, eframe::APP_KEY, &self.settings);
    }

    fn on_exit(&mut self, gl: Option<&glow::Context>) {
        self.player.save_position();
        // The render context must go before the GL context and the mpv core.
        let mut v = self.video.lock().unwrap();
        v.ctx = None;
        if let (Some(out), Some(gl)) = (v.hdr.take(), gl) {
            out.destroy(gl);
        }
        if let (Some(s), Some(gl)) = (v.sampler.take(), gl) {
            s.destroy(gl);
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 1.0]
    }
}

/// Shown when libmpv can't be loaded, so the user knows exactly what's missing.
pub struct FatalApp {
    pub message: String,
}

impl eframe::App for FatalApp {
    fn ui(&mut self, root: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = root.ctx().clone();
        let screen = root.max_rect();
        let bg = root.interact(screen, Id::unique("surface"), Sense::click_and_drag());
        if bg.drag_started() {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
        let pal = theme::pal();
        let p = root.painter();
        p.rect_filled(screen, 0.0, pal.surface);
        let c = screen.center();
        icons::paint(p, Icon::Error, Rect::from_center_size(c - vec2(0.0, 84.0), Vec2::splat(36.0)), Color32::from_rgb(0xff, 0xb4, 0xab));
        p.text(c - vec2(0.0, 40.0), Align2::CENTER_CENTER, "libmpv not found", FontId::new(22.0, theme::semibold()), pal.on_surface);
        p.text(
            c - vec2(0.0, 10.0),
            Align2::CENTER_CENTER,
            format!("Place {} next to the Open Preview executable.", crate::mpv::library_hint()),
            FontId::proportional(14.0),
            pal.on_surface_variant,
        );
        let mut job = LayoutJob::simple(self.message.clone(), FontId::proportional(12.0), pal.on_surface_variant, screen.width() - 60.0);
        job.halign = egui::Align::Center;
        let g = p.layout_job(job);
        p.galley(pos2(c.x, c.y + 20.0), g, pal.on_surface_variant);
        let close = Rect::from_min_size(pos2(screen.right() - CHROME_INSET - CONTROL_W, screen.top() + CHROME_INSET), vec2(CONTROL_W, CONTROL_H));
        if widgets::window_control(root, close, WindowGlyph::Close, Id::unique("close"), "").clicked() {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }
}

/// `text` cut to `max` characters, with an ellipsis if anything went.
fn ellipsize(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", text[..i].trim_end()),
        None => text.to_string(),
    }
}

fn speed_label(s: f64) -> String {
    let t = format!("{s:.2}");
    let t = t.trim_end_matches('0').trim_end_matches('.');
    format!("{t}×")
}

fn edge_at(p: Pos2, r: Rect, m: f32) -> Option<ResizeDirection> {
    let l = p.x - r.left() < m;
    let rt = r.right() - p.x < m;
    let t = p.y - r.top() < m;
    let b = r.bottom() - p.y < m;
    Some(match (l, rt, t, b) {
        (true, _, true, _) => ResizeDirection::NorthWest,
        (_, true, true, _) => ResizeDirection::NorthEast,
        (true, _, _, true) => ResizeDirection::SouthWest,
        (_, true, _, true) => ResizeDirection::SouthEast,
        (true, ..) => ResizeDirection::West,
        (_, true, ..) => ResizeDirection::East,
        (_, _, true, _) => ResizeDirection::North,
        (_, _, _, true) => ResizeDirection::South,
        _ => return None,
    })
}

fn resize_cursor(d: ResizeDirection) -> CursorIcon {
    match d {
        ResizeDirection::North | ResizeDirection::South => CursorIcon::ResizeVertical,
        ResizeDirection::East | ResizeDirection::West => CursorIcon::ResizeHorizontal,
        ResizeDirection::NorthWest | ResizeDirection::SouthEast => CursorIcon::ResizeNwSe,
        ResizeDirection::NorthEast | ResizeDirection::SouthWest => CursorIcon::ResizeNeSw,
    }
}
