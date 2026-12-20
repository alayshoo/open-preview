//! Material Symbols Rounded icons, drawn from the bundled subset fonts.

use egui::{Align2, Color32, FontId, Painter, Rect};

use super::theme::{self, SymbolCut};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Play,
    Pause,
    Replay,
    Back10,
    Forward10,
    Prev,
    Next,
    /// 0: none, 1: low, 2: high.
    Volume(u8),
    Muted,
    Subtitles,
    SubtitlesOff,
    Audio,
    Fullscreen,
    FullscreenExit,
    Check,
    Keyboard,
    More,
    Pin,
    Minimize,
    Maximize,
    Restore,
    Close,
    Folder,
    Star,
    Translate,
    TextSize,
    Timer,
    AddFile,
    Reset,
    Add,
    Remove,
    Error,
}

impl Icon {
    /// The glyph's codepoint in the Material Symbols fonts (see
    /// `scripts/make-symbols.py`, which keeps exactly these).
    fn codepoint(self) -> char {
        let cp = match self {
            Icon::Play => 0xe037,
            Icon::Pause => 0xe034,
            Icon::Replay => 0xe042,
            Icon::Back10 => 0xe059,
            Icon::Forward10 => 0xe056,
            Icon::Prev => 0xe045,
            Icon::Next => 0xe044,
            Icon::Volume(0) => 0xe04e,
            Icon::Volume(1) => 0xe04d,
            Icon::Volume(_) => 0xe050,
            Icon::Muted => 0xe04f,
            Icon::Subtitles => 0xe048,
            Icon::SubtitlesOff => 0xef72,
            Icon::Audio => 0xe1b8,
            Icon::Fullscreen => 0xf1ce,
            Icon::FullscreenExit => 0xf1cf,
            Icon::Check => 0xe5ca,
            Icon::Keyboard => 0xe312,
            Icon::More => 0xe5d3,
            Icon::Pin => 0xe6aa,
            Icon::Minimize => 0xe15b,
            Icon::Maximize => 0xe3c1,
            Icon::Restore => 0xe3e0,
            Icon::Close => 0xe14c,
            Icon::Folder => 0xe2c8,
            Icon::Star => 0xe838,
            Icon::Translate => 0xe8e2,
            Icon::TextSize => 0xe245,
            Icon::Timer => 0xe425,
            Icon::AddFile => 0xe89c,
            Icon::Reset => 0xf053,
            Icon::Add => 0xe145,
            Icon::Remove => 0xe15b,
            Icon::Error => 0xe000,
        };
        char::from_u32(cp).unwrap_or('?')
    }

    /// Icons that read as one solid shape are drawn filled; the rest outlined.
    fn default_cut(self) -> SymbolCut {
        match self {
            Icon::Play | Icon::Pause | Icon::Prev | Icon::Next | Icon::Volume(_) | Icon::Muted | Icon::Subtitles => {
                SymbolCut::Fill
            }
            _ => SymbolCut::Outline,
        }
    }
}

/// Paints `icon` centred in `rect`, at the rect's height. The symbols sit in
/// a full em, so centring the line centres the icon.
pub fn paint(p: &Painter, icon: Icon, rect: Rect, color: Color32) {
    paint_cut(p, icon, icon.default_cut(), rect, color);
}

pub fn paint_cut(p: &Painter, icon: Icon, cut: SymbolCut, rect: Rect, color: Color32) {
    let size = rect.width().min(rect.height());
    p.text(rect.center(), Align2::CENTER_CENTER, icon.codepoint(), FontId::new(size, theme::symbols(cut)), color);
}
