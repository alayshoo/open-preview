//! Custom-painted Material 3 Expressive controls.

use std::f32::consts::TAU;

use egui::epaint::{Mesh, PathShape, PathStroke, Shadow};
use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Id, Margin, Painter, Pos2, Rect, Response, Sense, Ui,
    Vec2, pos2, vec2,
};

use super::icons::{self, Icon};
use super::theme::{self, SymbolCut, pal};
use crate::player::{Chapter, format_time};

/// Fills `rect` with the scrim colour fading vertically from `top` to
/// `bottom` alpha.
pub fn vertical_gradient(p: &Painter, rect: Rect, top: f32, bottom: f32) {
    // A few stops with an ease curve looks much smoother than a linear ramp.
    const STEPS: usize = 8;
    let scrim = pal().scrim;
    let mut mesh = Mesh::default();
    for i in 0..=STEPS {
        let t = i as f32 / STEPS as f32;
        let eased = t * t * (3.0 - 2.0 * t);
        let a = top + (bottom - top) * eased;
        let color = scrim.gamma_multiply(a.clamp(0.0, 1.0));
        let y = rect.top() + rect.height() * t;
        mesh.colored_vertex(pos2(rect.left(), y), color);
        mesh.colored_vertex(pos2(rect.right(), y), color);
        if i > 0 {
            let b = (i as u32) * 2;
            mesh.add_triangle(b - 2, b - 1, b);
            mesh.add_triangle(b - 1, b, b + 1);
        }
    }
    p.add(egui::Shape::mesh(mesh));
}

/// A soft radial glow: `color` at the centre fading out by `radius`.
pub fn radial_glow(p: &Painter, center: Pos2, radius: Vec2, color: Color32) {
    const N: usize = 64;
    let mut mesh = Mesh::default();
    mesh.colored_vertex(center, color);
    for ring in 1..=6 {
        let t = ring as f32 / 6.0;
        let c = color.gamma_multiply((1.0 - t).powf(1.6));
        for i in 0..N {
            let a = i as f32 / N as f32 * TAU;
            mesh.colored_vertex(center + vec2(a.cos() * radius.x, a.sin() * radius.y) * t, c);
        }
    }
    let at = |ring: u32, i: usize| 1 + (ring - 1) * N as u32 + (i % N) as u32;
    for i in 0..N {
        mesh.add_triangle(0, at(1, i), at(1, i + 1));
        for ring in 1..6 {
            mesh.add_triangle(at(ring, i), at(ring + 1, i), at(ring, i + 1));
            mesh.add_triangle(at(ring, i + 1), at(ring + 1, i), at(ring + 1, i + 1));
        }
    }
    p.add(egui::Shape::mesh(mesh));
}

/// An icon with a faint shadow under it, so it reads over a bright frame.
fn glyph(p: &Painter, icon: Icon, cut: SymbolCut, rect: Rect, color: Color32) {
    let shadow = pal().scrim.gamma_multiply(0.45 * color.a() as f32 / 255.0);
    icons::paint_cut(p, icon, cut, rect.translate(vec2(0.0, 1.0)), shadow);
    icons::paint_cut(p, icon, cut, rect, color);
}

fn default_cut(icon: Icon) -> SymbolCut {
    match icon {
        Icon::Play | Icon::Pause | Icon::Prev | Icon::Next | Icon::Volume(_) | Icon::Muted | Icon::Subtitles => SymbolCut::Fill,
        _ => SymbolCut::Outline,
    }
}

/// A standard icon button: no container, a state layer on hover.
pub fn icon_button(ui: &mut Ui, rect: Rect, icon: Icon, id: Id, tooltip: &str) -> Response {
    icon_button_ex(ui, rect, icon, id, tooltip, false, false)
}

/// `on`: the thing it toggles is on (subtitles showing): the icon in the
/// primary colour. `open`: its menu is open: a tinted container behind it.
pub fn icon_button_ex(ui: &mut Ui, rect: Rect, icon: Icon, id: Id, tooltip: &str, on: bool, open: bool) -> Response {
    let resp = ui.interact(rect, id, Sense::click());
    let ctx = ui.ctx();
    let hover = ctx.animate_bool_with_time(id.with("h"), resp.hovered(), 0.12);
    let pressed = resp.is_pointer_button_down_on();
    let c = pal();
    let p = ui.painter();
    let side = rect.width().min(rect.height());
    let shape = Rect::from_center_size(rect.center(), Vec2::splat(side));
    // Pressed, the round state layer squares off a little: the expressive press.
    let radius = ctx.animate_value_with_time(id.with("r"), if pressed || open { 14.0 } else { side / 2.0 }, 0.15);
    if open {
        p.rect_filled(shape, radius, c.primary.gamma_multiply(0.18));
    }
    if hover > 0.0 {
        p.rect_filled(shape, radius, c.on_surface.gamma_multiply(0.10 * hover));
    }
    let size = (side * 0.5).round();
    let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(size));
    let color = if on || open { c.primary } else { c.on_surface };
    let cut = if on { SymbolCut::Fill } else { default_cut(icon) };
    glyph(p, icon, cut, icon_rect, color);
    if resp.hovered() {
        ctx.set_cursor_icon(CursorIcon::PointingHand);
    }
    if tooltip.is_empty() { resp } else { resp.on_hover_text_at_pointer(tooltip) }
}

/// The play button: a filled primary container, a rounded square while
/// playing that rounds into a pill while paused (`round` 0 → 1).
pub fn play_button(ui: &mut Ui, rect: Rect, icon: Icon, id: Id, round: f32) -> Response {
    let resp = ui.interact(rect, id, Sense::click());
    let ctx = ui.ctx();
    let hover = ctx.animate_bool_with_time(id.with("h"), resp.hovered(), 0.12);
    let pressed = ctx.animate_bool_with_time(id.with("p"), resp.is_pointer_button_down_on(), 0.1);
    let c = pal();
    let p = ui.painter();
    let full = rect.height() / 2.0;
    let radius = 16.0 + (full - 16.0) * round;
    let radius = radius + (12.0 - radius) * pressed;
    p.rect_filled(rect, radius, c.primary);
    if hover > 0.0 {
        p.rect_filled(rect, radius, c.on_primary.gamma_multiply(0.08 * hover));
    }
    let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat((rect.height() * 0.58).round()));
    icons::paint_cut(p, icon, SymbolCut::Fill, icon_rect, c.on_primary);
    if resp.hovered() {
        ctx.set_cursor_icon(CursorIcon::PointingHand);
    }
    resp
}

/// Glyphs for the title bar's window controls.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum WindowGlyph {
    Pin { on: bool },
    Minimize,
    Maximize,
    Restore,
    Close,
}

/// A window control: a thin glyph with no container until hovered, when a
/// soft rounded state layer comes up (the error container, for close).
pub fn window_control(ui: &mut Ui, rect: Rect, glyph_kind: WindowGlyph, id: Id, tooltip: &str) -> Response {
    let resp = ui.interact(rect, id, Sense::click());
    let hover = ui.ctx().animate_bool_with_time(id.with("h"), resp.hovered(), 0.15);
    let c = pal();
    let p = ui.painter();
    let close = glyph_kind == WindowGlyph::Close;
    if hover > 0.0 {
        let fill = if close { c.error_container.gamma_multiply(hover) } else { c.on_surface.gamma_multiply(0.12 * hover) };
        p.rect_filled(rect, 10.0, fill);
    }
    let (icon, cut, color) = match glyph_kind {
        WindowGlyph::Pin { on: true } => (Icon::Pin, SymbolCut::Fill, c.primary),
        WindowGlyph::Pin { on: false } => (Icon::Pin, SymbolCut::Light, c.on_surface),
        WindowGlyph::Minimize => (Icon::Minimize, SymbolCut::Light, c.on_surface),
        WindowGlyph::Maximize => (Icon::Maximize, SymbolCut::Light, c.on_surface),
        WindowGlyph::Restore => (Icon::Restore, SymbolCut::Light, c.on_surface),
        WindowGlyph::Close => (Icon::Close, SymbolCut::Light, theme::lerp_color(c.on_surface, c.on_error_container, hover)),
    };
    glyph(p, icon, cut, Rect::from_center_size(rect.center(), Vec2::splat(18.0)), color);
    if tooltip.is_empty() { resp } else { resp.on_hover_text_at_pointer(tooltip) }
}

// --- shapes -----------------------------------------------------------------

/// Fills a shape given by its radius at each angle (0 = up, clockwise),
/// which must be star-shaped about `center`: the scalloped "cookie" and
/// "burst" shapes of the Material 3 Expressive set. A one-pixel fade at the
/// edge stands in for anti-aliasing.
pub fn polar_shape(p: &Painter, center: Pos2, color: Color32, radius_at: impl Fn(f32) -> f32) {
    const N: usize = 240;
    let feather = 0.5;
    let mut mesh = Mesh::default();
    mesh.colored_vertex(center, color);
    for i in 0..N {
        let a = i as f32 / N as f32 * TAU;
        let r = radius_at(a);
        let dir = vec2(a.sin(), -a.cos());
        mesh.colored_vertex(center + dir * (r - feather), color);
        mesh.colored_vertex(center + dir * (r + feather), Color32::TRANSPARENT);
    }
    for i in 0..N as u32 {
        let j = (i + 1) % N as u32;
        let (ii, io, ji, jo) = (1 + 2 * i, 2 + 2 * i, 1 + 2 * j, 2 + 2 * j);
        mesh.add_triangle(0, ii, ji);
        mesh.add_triangle(ii, io, ji);
        mesh.add_triangle(ji, io, jo);
    }
    p.add(egui::Shape::mesh(mesh));
}

/// Radius at angle `a` of a scalloped circle: `lobes` bumps `depth` deep.
pub fn scallop(radius: f32, lobes: f32, depth: f32, rotation: f32) -> impl Fn(f32) -> f32 {
    move |a| radius * (1.0 - depth + depth * (lobes * (a - rotation)).cos())
}

/// Material's loading indicator: a shape that morphs through the
/// expressive set as it turns, in a round container.
pub fn loading_indicator(p: &Painter, center: Pos2, size: f32, time: f64, alpha: f32) {
    const SHAPES: [(f32, f32); 5] = [(7.0, 0.12), (9.0, 0.07), (4.0, 0.13), (12.0, 0.055), (5.0, 0.11)];
    const STEP: f64 = 0.65;
    let c = pal();
    p.circle_filled(center, size / 2.0, c.primary_container.gamma_multiply(alpha));
    let k = time / STEP;
    let i = k.floor() as usize;
    let t = k.fract() as f32;
    // Ease in and out, with a little overshoot, like a spring settling.
    let e = t * t * (3.0 - 2.0 * t);
    let e = e + (e * (1.0 - e)) * 0.4 * (TAU * e / 2.0).sin();
    let (a, b) = (SHAPES[i % SHAPES.len()], SHAPES[(i + 1) % SHAPES.len()]);
    let r = size * 0.36;
    let turn = (time * 2.2) as f32 + (i as f32 + e) * 0.9;
    let (fa, fb) = (scallop(r, a.0, a.1, turn), scallop(r, b.0, b.1, turn));
    polar_shape(p, center, c.primary.gamma_multiply(alpha), |ang| fa(ang) + (fb(ang) - fa(ang)) * e);
}

// --- small pieces -------------------------------------------------------------

/// A rounded container with an optional icon and text, centred on `anchor`
/// by `align`: toasts.
pub fn pill(p: &Painter, anchor: Pos2, align: Align2, icon: Option<Icon>, text: &str, alpha: f32) -> Rect {
    let c = pal();
    let galley = p.layout_no_wrap(text.to_string(), FontId::new(14.0, theme::semibold()), c.on_surface.gamma_multiply(alpha));
    let icon_w = if icon.is_some() { 28.0 } else { 0.0 };
    let size = vec2(galley.size().x + icon_w + 36.0, 44.0);
    let rect = align.anchor_size(anchor, size);
    let r = CornerRadius::same(22);
    p.add(Shadow { offset: [0, 6], blur: 20, spread: 0, color: c.scrim.gamma_multiply(0.5 * alpha) }.as_shape(rect, r));
    p.rect_filled(rect, r, c.container_highest.gamma_multiply(alpha));
    let mut x = rect.left() + 18.0;
    if let Some(icon) = icon {
        icons::paint(p, icon, Rect::from_center_size(pos2(x + 10.0, rect.center().y), Vec2::splat(20.0)), c.primary.gamma_multiply(alpha));
        x += icon_w;
    }
    p.galley(pos2(x, rect.center().y - galley.size().y / 2.0), galley, c.on_surface);
    rect
}

/// The volume readout shown while it changes: an icon tile, a bar, a number.
pub fn volume_pill(p: &Painter, anchor: Pos2, volume: f64, muted: bool, alpha: f32) {
    let c = pal();
    let rect = Align2::CENTER_TOP.anchor_size(anchor, vec2(244.0, 56.0));
    let r = CornerRadius::same(28);
    p.add(Shadow { offset: [0, 6], blur: 20, spread: 0, color: c.scrim.gamma_multiply(0.5 * alpha) }.as_shape(rect, r));
    p.rect_filled(rect, r, c.container_highest.gamma_multiply(alpha));
    let tile = Rect::from_min_size(rect.min + vec2(10.0, 10.0), vec2(36.0, 36.0));
    p.rect_filled(tile, 12.0, c.primary.gamma_multiply(alpha));
    let icon = volume_icon(volume, muted);
    icons::paint(p, icon, tile.shrink(8.0), c.on_primary.gamma_multiply(alpha));
    let frac = if muted { 0.0 } else { (volume / 150.0_f64.max(volume)).clamp(0.0, 1.0) as f32 };
    let (x0, x1, y) = (tile.right() + 14.0, rect.right() - 66.0, rect.center().y);
    let split = x0 + (x1 - x0) * frac;
    let bar = |a: f32, b: f32, color: Color32| {
        if b > a {
            p.rect_filled(Rect::from_x_y_ranges(a..=b, y - 3.0..=y + 3.0), 3.0, color);
        }
    };
    bar(x0, split - 3.0, c.primary.gamma_multiply(alpha));
    bar(split + 3.0, x1, c.secondary_container.gamma_multiply(alpha));
    let text = if muted { "Muted".to_string() } else { format!("{volume:.0}%") };
    p.text(pos2(rect.right() - 18.0, y), Align2::RIGHT_CENTER, text, FontId::new(15.0, theme::semibold()), c.on_surface.gamma_multiply(alpha));
}

pub fn volume_icon(volume: f64, muted: bool) -> Icon {
    match (muted, volume) {
        (true, _) => Icon::Muted,
        (_, v) if v <= 0.0 => Icon::Volume(0),
        (_, v) if v < 50.0 => Icon::Volume(1),
        _ => Icon::Volume(2),
    }
}

/// A key's name on a small rounded cap; returns its width.
pub fn keycap(p: &Painter, left_center: Pos2, text: &str) -> f32 {
    let c = pal();
    let galley = p.layout_no_wrap(text.to_string(), FontId::new(12.5, theme::semibold()), c.on_surface);
    let w = (galley.size().x + 18.0).max(28.0);
    let rect = Rect::from_min_size(pos2(left_center.x, left_center.y - 13.0), vec2(w, 26.0));
    p.rect_filled(rect, 8.0, c.container_highest);
    p.galley(rect.center() - galley.size() / 2.0, galley, c.on_surface);
    w
}

// --- buttons ------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    Filled,
    Tonal,
    Text,
}

fn button_job(icon: Option<Icon>, label: &str, extra: &str, color: Color32) -> (LayoutJob, f32) {
    let mut job = LayoutJob::default();
    job.append(label, 0.0, TextFormat::simple(FontId::new(15.0, theme::semibold()), color));
    if !extra.is_empty() {
        job.append(extra, 10.0, TextFormat::simple(FontId::proportional(15.0), color.gamma_multiply(0.72)));
    }
    (job, if icon.is_some() { 28.0 } else { 0.0 })
}

/// The size a `button` with this content takes.
pub fn button_size(p: &Painter, kind: ButtonKind, icon: Option<Icon>, label: &str, extra: &str) -> Vec2 {
    let (job, icon_w) = button_job(icon, label, extra, Color32::WHITE);
    let w = p.layout_job(job).size().x;
    let pad = if kind == ButtonKind::Text { 28.0 } else if icon.is_some() { 42.0 } else { 48.0 };
    vec2(w + icon_w + pad, if kind == ButtonKind::Text { 40.0 } else { 48.0 })
}

/// A common button: a pill holding an optional icon, a label and a dimmer
/// extra (a shortcut).
pub fn button(ui: &mut Ui, rect: Rect, kind: ButtonKind, icon: Option<Icon>, label: &str, extra: &str, id: Id) -> Response {
    let resp = ui.interact(rect, id, Sense::click());
    let ctx = ui.ctx();
    let hover = ctx.animate_bool_with_time(id.with("h"), resp.hovered(), 0.12);
    let pressed = ctx.animate_bool_with_time(id.with("p"), resp.is_pointer_button_down_on(), 0.1);
    let c = pal();
    let (fill, fg) = match kind {
        ButtonKind::Filled => (c.primary, c.on_primary),
        ButtonKind::Tonal => (c.secondary_container, c.on_secondary_container),
        ButtonKind::Text => (Color32::TRANSPARENT, c.primary),
    };
    let radius = rect.height() / 2.0;
    let radius = radius + (10.0 - radius) * pressed;
    let p = ui.painter();
    p.rect_filled(rect, radius, fill);
    if hover > 0.0 {
        p.rect_filled(rect, radius, fg.gamma_multiply(0.08 * hover));
    }
    let (job, icon_w) = button_job(icon, label, extra, fg);
    let galley = p.layout_job(job);
    let w = galley.size().x + icon_w;
    let mut x = rect.center().x - w / 2.0;
    if let Some(icon) = icon {
        icons::paint(p, icon, Rect::from_center_size(pos2(x + 10.0, rect.center().y), Vec2::splat(20.0)), fg);
        x += icon_w;
    }
    p.galley(pos2(x, rect.center().y - galley.size().y / 2.0), galley, fg);
    if resp.hovered() {
        ctx.set_cursor_icon(CursorIcon::PointingHand);
    }
    resp
}

/// Clickable text in a pill, e.g. the "1.25×" speed button.
pub fn text_button(ui: &mut Ui, rect: Rect, text: &str, id: Id, open: bool) -> Response {
    let resp = ui.interact(rect, id, Sense::click());
    let hover = ui.ctx().animate_bool_with_time(id.with("h"), resp.hovered(), 0.12);
    let c = pal();
    let p = ui.painter();
    let shape = rect.shrink2(vec2(0.0, 4.0));
    if open {
        p.rect_filled(shape, 14.0, c.primary.gamma_multiply(0.18));
    }
    if hover > 0.0 {
        p.rect_filled(shape, if open { 14.0 } else { shape.height() / 2.0 }, c.on_surface.gamma_multiply(0.10 * hover));
    }
    let color = if open { c.primary } else { c.on_surface };
    let font = FontId::new(14.5, theme::semibold());
    p.text(rect.center() + vec2(0.0, 1.0), Align2::CENTER_CENTER, text, font.clone(), c.scrim.gamma_multiply(0.45));
    p.text(rect.center(), Align2::CENTER_CENTER, text, font, color);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    resp
}

// --- seek bar -----------------------------------------------------------------

pub enum SeekEvent {
    None,
    /// The pointer is held on the bar (cheap keyframe seek).
    Scrub(f64),
    /// Released; seek exactly here.
    Commit(f64),
}

/// Space kept clear either side of the head, and either side of a chapter cut.
const HEAD_GAP: f32 = 6.0;
const CHAPTER_GAP: f32 = 4.0;
const TRACK: f32 = 4.0;
const WAVELENGTH: f32 = 28.0;
const AMPLITUDE: f32 = 3.0;

/// The timeline: Material 3 Expressive's wavy slider. The played part waves
/// while the video plays and lies flat when it stops; the track is cut by
/// chapters and either side of a slim vertical head.
pub struct SeekBar<'a> {
    pub position: f64,
    pub duration: f64,
    pub chapters: &'a [Chapter],
    pub playing: bool,
}

impl SeekBar<'_> {
    /// `rect` is the control, its middle the track; the hit area is its height.
    pub fn show(self, ui: &mut Ui, rect: Rect, id: Id) -> SeekEvent {
        let resp = ui.interact(rect, id, Sense::click_and_drag());
        let ctx = ui.ctx().clone();
        let c = pal();
        let dur = self.duration.max(0.001);
        let (left, width) = (rect.left(), rect.width().max(1.0));
        let time_at = |x: f32| ((x - left) / width).clamp(0.0, 1.0) as f64 * dur;
        let x_at = |t: f64| left + width * (t / dur).clamp(0.0, 1.0) as f32;

        let dragging = resp.is_pointer_button_down_on();
        let hovering = resp.hovered() || dragging;
        let pointer = if dragging || resp.clicked() || resp.drag_stopped() {
            resp.interact_pointer_pos()
        } else {
            resp.hover_pos()
        };
        let pointer_t = pointer.map(|p| time_at(p.x));
        // While held, the head goes where the pointer is.
        let position = if dragging { pointer_t.unwrap_or(self.position) } else { self.position };
        let split_x = x_at(position);
        let cy = rect.center().y;

        let travel = |key: &str, target: f32, secs: f32| ctx.animate_value_with_time(id.with(key), target, secs);
        let amp = travel("amp", if self.playing && !dragging { AMPLITUDE } else { 0.0 }, 0.4);
        let head_h = travel("head-h", if dragging { 36.0 } else if hovering { 32.0 } else { 28.0 }, 0.15);
        let head_w = travel("head-w", if dragging { 2.0 } else { 4.0 }, 0.15);
        // The wave travels with the picture: still when paused, at the
        // video's pace when playing.
        let phase = (self.position as f32 * TAU * 0.6) % TAU;

        let p = ui.painter();
        let mut cuts: Vec<f64> = self.chapters.iter().map(|c| c.start).filter(|t| *t > 0.0 && *t < dur).collect();
        cuts.sort_by(f64::total_cmp);
        cuts.dedup();
        let mut bounds = vec![0.0];
        bounds.extend(cuts);
        bounds.push(dur);

        let rest = c.on_secondary_container.gamma_multiply(0.32);
        for pair in bounds.windows(2) {
            let (from, to) = (pair[0], pair[1]);
            let a = x_at(from) + if from > 0.0 { CHAPTER_GAP / 2.0 } else { 0.0 };
            let b = x_at(to) - if to < dur { CHAPTER_GAP / 2.0 } else { 0.0 };
            let played_end = b.min(split_x - HEAD_GAP);
            if played_end > a {
                wave(p, a, played_end, cy, left, amp, phase, c.primary);
            }
            let ahead = a.max(split_x + HEAD_GAP);
            if b > ahead {
                line(p, ahead, b, cy, rest);
            }
        }
        // The stop indicator at the end of the track.
        if rect.right() - split_x > HEAD_GAP + 6.0 {
            p.circle_filled(pos2(rect.right() - TRACK / 2.0, cy), TRACK / 2.0, c.on_secondary_container);
        }

        if let (Some(hp), false) = (resp.hover_pos(), dragging) {
            let x = hp.x.clamp(left, left + width);
            if (x - split_x).abs() > HEAD_GAP {
                p.rect_filled(Rect::from_center_size(pos2(x, cy), vec2(2.0, 14.0)), 1.0, c.on_surface.gamma_multiply(0.9));
            }
        }

        let head = Rect::from_center_size(pos2(split_x, cy), vec2(head_w, head_h));
        p.rect_filled(head, head_w / 2.0, c.primary);

        if let Some(t) = pointer_t.filter(|_| hovering) {
            let chapter = self.chapters.iter().rev().find(|c| c.start <= t).map(|c| c.title.as_str()).filter(|s| !s.is_empty());
            bubble(p, rect, cy - 24.0, pointer.map_or(split_x, |p| p.x.clamp(left, left + width)), t, chapter);
            ctx.set_cursor_icon(CursorIcon::PointingHand);
        }

        if resp.clicked() || resp.drag_stopped() {
            pointer_t.map_or(SeekEvent::None, SeekEvent::Commit)
        } else if dragging {
            pointer_t.map_or(SeekEvent::None, SeekEvent::Scrub)
        } else {
            SeekEvent::None
        }
    }
}

/// A round-capped straight piece of track.
fn line(p: &Painter, a: f32, b: f32, y: f32, color: Color32) {
    let r = Rect::from_x_y_ranges(a..=b.max(a + TRACK), y - TRACK / 2.0..=y + TRACK / 2.0);
    p.rect_filled(r, TRACK / 2.0, color);
}

/// A played piece: a sine wave from `a` to `b`, in phase with the whole
/// track (which starts at `origin`) so cut pieces line up.
#[allow(clippy::too_many_arguments)]
fn wave(p: &Painter, a: f32, b: f32, y: f32, origin: f32, amp: f32, phase: f32, color: Color32) {
    if amp < 0.05 || b - a < 3.0 {
        line(p, a, b, y, color);
        return;
    }
    let (a, b) = (a + TRACK / 2.0, (b - TRACK / 2.0).max(a + TRACK / 2.0));
    let at = |x: f32| pos2(x, y + amp * (TAU * (x - origin) / WAVELENGTH - phase).sin());
    let n = ((b - a) / 1.5).ceil().max(1.0) as usize;
    let pts: Vec<Pos2> = (0..=n).map(|i| at(a + (b - a) * i as f32 / n as f32)).collect();
    let (first, last) = (pts[0], pts[pts.len() - 1]);
    p.add(PathShape::line(pts, PathStroke::new(TRACK, color)));
    p.circle_filled(first, TRACK / 2.0, color);
    p.circle_filled(last, TRACK / 2.0, color);
}

/// What's under the pointer, above the bar: a primary pill with the time and
/// the chapter's name, centred on the pointer and kept over the track.
fn bubble(p: &Painter, track: Rect, bottom: f32, x: f32, t: f64, chapter: Option<&str>) {
    let c = pal();
    let mut job = LayoutJob::default();
    job.append(&format_time(t), 0.0, TextFormat::simple(FontId::new(13.0, theme::semibold()), c.on_primary));
    if let Some(name) = chapter {
        let name: String = if name.chars().count() > 32 { format!("{}…", name.chars().take(31).collect::<String>()) } else { name.into() };
        job.append(&format!("·  {name}"), 6.0, TextFormat::simple(FontId::proportional(13.0), c.on_primary.gamma_multiply(0.8)));
    }
    let galley = p.layout_job(job);
    let size = galley.size() + vec2(24.0, 12.0);
    let left = (x - size.x / 2.0).clamp(track.left(), (track.right() - size.x).max(track.left()));
    let r = Rect::from_min_size(pos2(left, bottom - size.y), size);
    p.add(Shadow { offset: [0, 4], blur: 14, spread: 0, color: c.scrim.gamma_multiply(0.5) }.as_shape(r, CornerRadius::same(14)));
    p.rect_filled(r, 14.0, c.primary);
    p.galley(r.center() - galley.size() / 2.0, galley, c.on_primary);
}

// --- volume slider --------------------------------------------------------------

pub enum SliderEvent {
    None,
    Value(f64),
    /// A click on the icon set into the track.
    IconClicked,
}

/// Material 3 Expressive's small slider with its icon inset: a 24px track,
/// filled up to a slim tall handle, the rest a quieter container with a stop
/// dot. Dragging anywhere sets the value; a click on the icon is the
/// caller's (mute).
pub fn volume_slider(ui: &mut Ui, rect: Rect, id: Id, value: f64, max: f64, icon: Icon) -> SliderEvent {
    const GAP: f32 = 5.0;
    const ICON_ZONE: f32 = 30.0;
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    let ctx = ui.ctx().clone();
    let c = pal();
    let (left, right) = (rect.left(), rect.right());
    let width = (right - left).max(10.0);
    let frac = (value / max).clamp(0.0, 1.0) as f32;
    // The handle travels between the icon and the end.
    let lo = left + 2.0;
    let span = width - 4.0;
    let head_x = lo + frac * span;

    // The icon sits at the start of the filled part; when the handle is too
    // close to the start for it, it moves just past the handle.
    let icon_x = if head_x > left + ICON_ZONE { left + 16.0 } else { head_x + GAP + 14.0 };
    let icon_rect = Rect::from_center_size(pos2(icon_x, rect.center().y), Vec2::splat(18.0));

    let held = resp.is_pointer_button_down_on();
    let mode_id = id.with("mode");
    let mut out = SliderEvent::None;
    if let Some(pointer) = resp.interact_pointer_pos().filter(|_| held) {
        if ctx.input(|i| i.pointer.primary_pressed()) {
            // 0: pressed on the icon (a click, until it moves); 1: dragging.
            let on_icon = (pointer.x - icon_x).abs() < ICON_ZONE / 2.0;
            ctx.data_mut(|d| d.insert_temp(mode_id, if on_icon { 0u8 } else { 1u8 }));
        }
        let mut mode: u8 = ctx.data(|d| d.get_temp(mode_id)).unwrap_or(1);
        if mode == 0 && resp.drag_delta().length() > 0.0 && ctx.input(|i| i.pointer.press_origin()).is_some_and(|o| (o - pointer).length() > 4.0) {
            mode = 1;
            ctx.data_mut(|d| d.insert_temp(mode_id, 1u8));
        }
        if mode == 1 {
            let f = ((pointer.x - lo) / span).clamp(0.0, 1.0) as f64;
            let next = (f * max).round();
            if (next - value).abs() >= 1.0 {
                out = SliderEvent::Value(next);
            }
        }
    }
    if resp.clicked() && ctx.data(|d| d.get_temp::<u8>(mode_id)) == Some(0) {
        out = SliderEvent::IconClicked;
    }

    let head_h = ctx.animate_value_with_time(id.with("hh"), if held { 44.0 } else { 40.0 }, 0.15);
    let head_w = ctx.animate_value_with_time(id.with("hw"), if held { 2.0 } else { 4.0 }, 0.15);
    let p = ui.painter();
    let track = Rect::from_center_size(rect.center(), vec2(width, 24.0));
    let (outer, inner) = (12u8, 4u8);
    let act_end = head_x - GAP;
    if act_end > left + 1.0 {
        let r = CornerRadius { nw: outer, sw: outer, ne: inner, se: inner };
        p.rect_filled(Rect::from_x_y_ranges(left..=act_end, track.y_range()), r, c.primary);
    }
    let ina_start = head_x + GAP;
    if right > ina_start + 1.0 {
        let r = CornerRadius { nw: inner, sw: inner, ne: outer, se: outer };
        p.rect_filled(Rect::from_x_y_ranges(ina_start..=right, track.y_range()), r, c.secondary_container);
        if right - ina_start > 16.0 {
            p.circle_filled(pos2(right - 10.0, track.center().y), 2.0, c.on_secondary_container);
        }
    }
    p.rect_filled(Rect::from_center_size(pos2(head_x, track.center().y), vec2(head_w, head_h)), head_w / 2.0, c.primary);
    let icon_color = if icon_x < head_x { c.on_primary } else { c.on_secondary_container };
    icons::paint_cut(p, icon, SymbolCut::Fill, icon_rect, icon_color);
    if resp.hovered() || held {
        ctx.set_cursor_icon(CursorIcon::PointingHand);
    }
    out
}

// --- menus ---------------------------------------------------------------------

/// Where a group sits in a menu: the menu's outer corners are round, the
/// corners between groups tight, Material 3 Expressive's segmented menus.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum GroupPos {
    Only,
    First,
    Middle,
    Last,
}


pub fn menu_group<R>(ui: &mut Ui, pos: GroupPos, add: impl FnOnce(&mut Ui) -> R) -> R {
    let (big, small) = (20u8, 6u8);
    let r = match pos {
        GroupPos::Only => CornerRadius::same(big),
        GroupPos::First => CornerRadius { nw: big, ne: big, sw: small, se: small },
        GroupPos::Middle => CornerRadius::same(small),
        GroupPos::Last => CornerRadius { nw: small, ne: small, sw: big, se: big },
    };
    Frame::new()
        .fill(pal().container)
        .corner_radius(r)
        .inner_margin(Margin::same(4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            add(ui)
        })
        .inner
}

pub fn menu_header(ui: &mut Ui, text: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
    ui.painter().text(
        pos2(rect.left() + 12.0, rect.center().y + 2.0),
        Align2::LEFT_CENTER,
        text,
        FontId::new(12.5, theme::semibold()),
        pal().on_surface_variant,
    );
}

/// A row inside a menu: a leading icon (a check, when `checked`), the label
/// and a dimmer detail. The chosen row is a tertiary pill.
pub fn menu_row(ui: &mut Ui, icon: Option<Icon>, label: &str, detail: &str, checked: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click());
    let c = pal();
    let p = ui.painter();
    let hover = ui.ctx().animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.1);
    if checked {
        p.rect_filled(rect, 22.0, c.tertiary_container);
    }
    if hover > 0.0 {
        p.rect_filled(rect, if checked { 22.0 } else { 12.0 }, c.on_surface.gamma_multiply(0.08 * hover));
    }
    let (fg, dim) = if checked { (c.on_tertiary_container, c.on_tertiary_container) } else { (c.on_surface, c.on_surface_variant) };
    let lead = if checked { Some(Icon::Check) } else { icon };
    if let Some(icon) = lead {
        icons::paint(p, icon, Rect::from_center_size(pos2(rect.left() + 22.0, rect.center().y), Vec2::splat(20.0)), dim);
    }
    let detail_w = if detail.is_empty() {
        0.0
    } else {
        let g = p.layout_no_wrap(detail.to_string(), FontId::proportional(12.5), dim);
        let w = g.size().x;
        p.galley(pos2(rect.right() - 14.0 - w, rect.center().y - g.size().y / 2.0), g, dim);
        w + 12.0
    };
    let mut job = LayoutJob::simple_singleline(label.to_string(), FontId::proportional(14.5), fg);
    job.wrap = egui::text::TextWrapping {
        max_width: (rect.width() - 44.0 - 14.0 - detail_w).max(20.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let g = p.layout_job(job);
    p.galley(pos2(rect.left() + 44.0, rect.center().y - g.size().y / 2.0), g, fg);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    resp
}

/// A row with a connected "−  value  +" button group. Returns -1, 0 or +1.
pub fn menu_stepper(ui: &mut Ui, icon: Icon, label: &str, value: &str) -> i32 {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
    let c = pal();
    let p = ui.painter().clone();
    icons::paint(&p, icon, Rect::from_center_size(pos2(rect.left() + 22.0, rect.center().y), Vec2::splat(20.0)), c.on_surface_variant);
    p.text(pos2(rect.left() + 44.0, rect.center().y), Align2::LEFT_CENTER, label, FontId::proportional(14.5), c.on_surface);
    let cy = rect.center().y;
    let plus = Rect::from_center_size(pos2(rect.right() - 8.0 - 18.0, cy), vec2(36.0, 32.0));
    let val = Rect::from_center_size(pos2(plus.left() - 2.0 - 31.0, cy), vec2(62.0, 32.0));
    let minus = Rect::from_center_size(pos2(val.left() - 2.0 - 18.0, cy), vec2(36.0, 32.0));
    p.rect_filled(val, 6.0, c.container_highest);
    p.text(val.center(), Align2::CENTER_CENTER, value, FontId::new(13.0, theme::semibold()), c.on_surface);
    let mut out = 0;
    for (r, sign, icon, radius) in [
        (minus, -1, Icon::Remove, CornerRadius { nw: 16, sw: 16, ne: 6, se: 6 }),
        (plus, 1, Icon::Add, CornerRadius { nw: 6, sw: 6, ne: 16, se: 16 }),
    ] {
        let id = Id::unique(("stepper", label, sign));
        let resp = ui.interact(r, id, Sense::click());
        let pressed = resp.is_pointer_button_down_on();
        let radius = if pressed { CornerRadius::same(10) } else { radius };
        let bg = if resp.hovered() { theme::lerp_color(c.container_highest, c.on_surface, 0.08) } else { c.container_highest };
        p.rect_filled(r, radius, bg);
        icons::paint(&p, icon, Rect::from_center_size(r.center(), Vec2::splat(18.0)), c.on_surface);
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if resp.clicked() {
            out = sign;
        }
    }
    out
}

/// A connected button group of choices, one selected (a full pill), as
/// Material 3 Expressive's segmented buttons. Returns the one clicked.
pub fn segmented(ui: &mut Ui, labels: &[String], selected: Option<usize>, id: Id) -> Option<usize> {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::hover());
    let row = rect.shrink2(vec2(8.0, 6.0));
    let c = pal();
    let p = ui.painter().clone();
    let n = labels.len().max(1);
    let gap = 2.0;
    let w = (row.width() - gap * (n - 1) as f32) / n as f32;
    let mut out = None;
    for (i, label) in labels.iter().enumerate() {
        let r = Rect::from_min_size(pos2(row.left() + i as f32 * (w + gap), row.top()), vec2(w, row.height()));
        let resp = ui.interact(r, id.with(i), Sense::click());
        let on = selected == Some(i);
        let full = (r.height() / 2.0) as u8;
        let radius = if on {
            CornerRadius::same(full)
        } else {
            let (l, rr) = (if i == 0 { full } else { 8 }, if i + 1 == n { full } else { 8 });
            CornerRadius { nw: l, sw: l, ne: rr, se: rr }
        };
        let (bg, fg) = if on { (c.primary, c.on_primary) } else { (c.container_highest, c.on_surface) };
        let bg = if resp.hovered() && !on { theme::lerp_color(bg, c.on_surface, 0.08) } else { bg };
        p.rect_filled(r, radius, bg);
        p.text(r.center(), Align2::CENTER_CENTER, label, FontId::new(13.5, theme::semibold()), fg);
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if resp.clicked() {
            out = Some(i);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Presses at `x` and lets go at `to`, a frame each, on a 140px volume
    /// slider showing `value` of 130; returns what the slider said.
    fn press(value: f64, x: f32, to: f32) -> Vec<SliderEvent> {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let rect = Rect::from_min_size(pos2(10.0, 10.0), vec2(140.0, 48.0));
        let y = rect.center().y;
        let events = [
            vec![egui::Event::PointerMoved(pos2(x, y))],
            vec![egui::Event::PointerButton { pos: pos2(x, y), button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() }],
            vec![egui::Event::PointerMoved(pos2(to, y))],
            vec![egui::Event::PointerButton { pos: pos2(to, y), button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() }],
            vec![],
        ];
        let mut out = Vec::new();
        for (n, events) in events.into_iter().enumerate() {
            let input = egui::RawInput { events, time: Some(n as f64 * 0.05), ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| {
                out.push(volume_slider(ui, rect, Id::unique("v"), value, 130.0, Icon::Muted));
            });
            // No renderer here to take the font atlas.
            output.textures_delta.clear();
        }
        out
    }

    fn clicked(events: &[SliderEvent]) -> bool {
        events.iter().any(|e| matches!(e, SliderEvent::IconClicked))
    }

    fn set(events: &[SliderEvent]) -> bool {
        events.iter().any(|e| matches!(e, SliderEvent::Value(_)))
    }

    #[test]
    fn the_icon_mutes_and_unmutes() {
        // Loud: the icon at the start of the filled part.
        let e = press(100.0, 26.0, 26.0);
        assert!(clicked(&e) && !set(&e));
        // Muted (or quiet): the icon past the handle, and still a click.
        let e = press(0.0, 31.0, 31.0);
        assert!(clicked(&e) && !set(&e));
        let e = press(5.0, 36.0, 36.0);
        assert!(clicked(&e) && !set(&e));
    }

    #[test]
    fn dragging_sets_the_volume() {
        let e = press(100.0, 120.0, 60.0);
        assert!(set(&e) && !clicked(&e));
        // Even starting on the icon, once the pointer moves.
        let e = press(100.0, 26.0, 100.0);
        assert!(set(&e) && !clicked(&e));
    }
}
