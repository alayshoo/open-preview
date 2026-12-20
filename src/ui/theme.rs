//! Material 3 Expressive colour, drawn from the picture.
//!
//! Every role comes from one hue: the video's own (see `crate::accent`), or a
//! deep blue when there's no video or no colour in it. The roles are fixed
//! tones of a few tonal palettes around that hue, so whatever the picture,
//! the controls keep the same lightness and contrast; only their hue moves.

use std::sync::{LazyLock, RwLock};

use egui::{Color32, FontData, FontDefinitions, FontFamily};
use material_colors::palette::TonalPalette;

/// The deep blue (HCT hue) used when the picture gives no colour.
pub const DEFAULT_HUE: f64 = 258.0;

/// The colour roles the UI draws with, for dark surfaces over video.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Palette {
    pub primary: Color32,
    pub on_primary: Color32,
    pub primary_container: Color32,
    pub on_primary_container: Color32,
    pub secondary_container: Color32,
    pub on_secondary_container: Color32,
    pub tertiary: Color32,
    pub tertiary_container: Color32,
    pub on_tertiary_container: Color32,
    pub surface: Color32,
    pub container: Color32,
    pub container_high: Color32,
    pub container_highest: Color32,
    pub on_surface: Color32,
    pub on_surface_variant: Color32,
    pub outline_variant: Color32,
    pub error_container: Color32,
    pub on_error_container: Color32,
    /// The near-black of the primary hue that the gradients behind the
    /// controls, and dialog scrims, fade to.
    pub scrim: Color32,
}

impl Palette {
    /// A dark scheme around `hue`: primary at chroma 48, a quiet secondary a
    /// little to one side, a tertiary a little further (never Material's
    /// default 60° away, which turns a blue scheme's highlights pink), and
    /// faintly tinted neutrals.
    pub fn from_hue(hue: f64) -> Self {
        let tone = |p: &TonalPalette, t: i32| {
            let c = p.tone(t);
            Color32::from_rgb(c.red, c.green, c.blue)
        };
        let primary = TonalPalette::from_hue_and_chroma(hue, 48.0);
        let secondary = TonalPalette::from_hue_and_chroma(hue - 8.0, 18.0);
        let tertiary = TonalPalette::from_hue_and_chroma(hue - 14.0, 30.0);
        let neutral = TonalPalette::from_hue_and_chroma(hue, 10.0);
        Palette {
            primary: tone(&primary, 80),
            on_primary: tone(&primary, 20),
            primary_container: tone(&primary, 30),
            on_primary_container: tone(&primary, 90),
            secondary_container: tone(&secondary, 30),
            on_secondary_container: tone(&secondary, 90),
            tertiary: tone(&tertiary, 80),
            tertiary_container: tone(&tertiary, 30),
            on_tertiary_container: tone(&tertiary, 90),
            surface: tone(&neutral, 6),
            container: tone(&neutral, 12),
            container_high: tone(&neutral, 17),
            container_highest: tone(&neutral, 22),
            on_surface: tone(&neutral, 90),
            on_surface_variant: tone(&neutral, 80),
            outline_variant: tone(&neutral, 30),
            error_container: Color32::from_rgb(0x93, 0x00, 0x0a),
            on_error_container: Color32::from_rgb(0xff, 0xda, 0xd6),
            scrim: tone(&primary, 4),
        }
    }

    /// `self` at `t` = 0 to `other` at `t` = 1, role by role.
    pub fn lerp(&self, other: &Palette, t: f32) -> Palette {
        let l = |a: Color32, b: Color32| lerp_color(a, b, t);
        Palette {
            primary: l(self.primary, other.primary),
            on_primary: l(self.on_primary, other.on_primary),
            primary_container: l(self.primary_container, other.primary_container),
            on_primary_container: l(self.on_primary_container, other.on_primary_container),
            secondary_container: l(self.secondary_container, other.secondary_container),
            on_secondary_container: l(self.on_secondary_container, other.on_secondary_container),
            tertiary: l(self.tertiary, other.tertiary),
            tertiary_container: l(self.tertiary_container, other.tertiary_container),
            on_tertiary_container: l(self.on_tertiary_container, other.on_tertiary_container),
            surface: l(self.surface, other.surface),
            container: l(self.container, other.container),
            container_high: l(self.container_high, other.container_high),
            container_highest: l(self.container_highest, other.container_highest),
            on_surface: l(self.on_surface, other.on_surface),
            on_surface_variant: l(self.on_surface_variant, other.on_surface_variant),
            outline_variant: l(self.outline_variant, other.outline_variant),
            error_container: l(self.error_container, other.error_container),
            on_error_container: l(self.on_error_container, other.on_error_container),
            scrim: l(self.scrim, other.scrim),
        }
    }

}

static CURRENT: LazyLock<RwLock<Palette>> = LazyLock::new(|| RwLock::new(Palette::from_hue(DEFAULT_HUE)));

/// The palette this frame draws with.
pub fn pal() -> Palette {
    *CURRENT.read().unwrap()
}

/// Makes `p` the palette, and egui's own widgets (tooltips, scrollbars)
/// follow it.
pub fn set(ctx: &egui::Context, p: Palette) {
    if *CURRENT.read().unwrap() == p {
        return;
    }
    *CURRENT.write().unwrap() = p;
    apply_style(ctx, &p);
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()), mix(a.a(), b.a()))
}

/// Named font family for semi-bold text (falls back to the regular face).
pub fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

/// Material Symbols Rounded, in the three cuts `icons` uses.
pub fn symbols(cut: SymbolCut) -> FontFamily {
    FontFamily::Name(
        match cut {
            SymbolCut::Outline => "symbols-outline",
            SymbolCut::Fill => "symbols-fill",
            SymbolCut::Light => "symbols-light",
        }
        .into(),
    )
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SymbolCut {
    Outline,
    Fill,
    /// Weight 300, for the window controls.
    Light,
}

/// Figtree for text, bundled so it looks the same on every machine, and the
/// subset of Material Symbols that `scripts/make-symbols.py` makes, for icons.
/// egui's own fonts stay behind Figtree as fallbacks.
pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let regular = include_bytes!("../../assets/fonts/Figtree-Regular.ttf");
    let semibold_face = include_bytes!("../../assets/fonts/Figtree-SemiBold.ttf");
    fonts.font_data.insert("figtree".into(), FontData::from_static(regular).into());
    fonts.font_data.insert("figtree-semibold".into(), FontData::from_static(semibold_face).into());

    let fallbacks = fonts.families.entry(FontFamily::Proportional).or_default().clone();
    let mut proportional = vec!["figtree".to_string()];
    proportional.extend(fallbacks.iter().cloned());
    let mut semibold_family = vec!["figtree-semibold".to_string()];
    semibold_family.extend(fallbacks);
    fonts.families.insert(FontFamily::Proportional, proportional);
    fonts.families.insert(semibold(), semibold_family);

    for (cut, name, data) in [
        (SymbolCut::Outline, "symbols-outline", &include_bytes!("../../assets/fonts/MaterialSymbolsRounded-outline.ttf")[..]),
        (SymbolCut::Fill, "symbols-fill", &include_bytes!("../../assets/fonts/MaterialSymbolsRounded-fill.ttf")[..]),
        (SymbolCut::Light, "symbols-light", &include_bytes!("../../assets/fonts/MaterialSymbolsRounded-light.ttf")[..]),
    ] {
        fonts.font_data.insert(name.into(), FontData::from_static(data).into());
        fonts.families.insert(symbols(cut), vec![name.to_string()]);
    }
    ctx.set_fonts(fonts);

    ctx.all_styles_mut(|style| {
        style.visuals = egui::Visuals::dark();
        style.visuals.panel_fill = Color32::BLACK;
        // Tooltips: Material's plain tooltip, a small rounded container.
        style.visuals.window_stroke = egui::Stroke::NONE;
        style.visuals.window_corner_radius = egui::CornerRadius::same(8);
        style.visuals.popup_shadow = egui::Shadow { offset: [0, 4], blur: 16, spread: 0, color: Color32::TRANSPARENT };
        // Scrollbars beside the content rather than over it: a 6px rounded
        // thumb, no track.
        let mut scroll = egui::style::ScrollStyle::solid();
        scroll.bar_width = 6.0;
        scroll.bar_inner_margin = 4.0;
        scroll.bar_outer_margin = 2.0;
        scroll.dormant_background_opacity = 0.0;
        scroll.active_background_opacity = 0.0;
        scroll.interact_background_opacity = 0.0;
        scroll.dormant_handle_opacity = 1.0;
        scroll.active_handle_opacity = 1.0;
        scroll.interact_handle_opacity = 1.0;
        style.spacing.scroll = scroll;
        style.interaction.tooltip_delay = 0.4;
    });
    apply_style(ctx, &pal());
}

/// The colours of egui's own widgets (tooltips, scrollbars, selection): only
/// what the palette changes, as this runs every frame of a fade.
fn apply_style(ctx: &egui::Context, p: &Palette) {
    let p = *p;
    ctx.all_styles_mut(move |style| {
        let v = &mut style.visuals;
        v.window_fill = p.container_highest;
        v.override_text_color = Some(p.on_surface);
        v.selection.bg_fill = p.primary_container;
        v.popup_shadow.color = p.scrim.gamma_multiply(0.6);
        v.widgets.inactive.bg_fill = p.outline_variant;
        v.widgets.hovered.bg_fill = p.on_surface_variant;
        v.widgets.active.bg_fill = p.on_surface_variant;
    });
}
