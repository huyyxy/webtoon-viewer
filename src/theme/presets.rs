use super::{DAY_PALETTE, NIGHT_PALETTE, Palette};
use crate::i18n::Language;
use eframe::egui::Color32;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeMode {
    Day,
    Persimmon,
    Lime,
    Strawberry,
    Pool,
    // Keep the saved appearance keys when a preset changes its display name.
    #[serde(rename = "grape")]
    Mango,
    #[serde(rename = "mulberry")]
    MidnightBlue,
    Chalk,
    Ochre,
    Mist,
    Clay,
    Sage,
    Lapis,
    #[default]
    #[serde(other)]
    Night,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Appearance {
    pub theme: ThemeMode,
}

impl Appearance {
    pub fn load() -> anyhow::Result<Self> {
        crate::state::read(&crate::state::path("appearance.toml")?)
    }
    pub fn save(&self) -> anyhow::Result<()> {
        crate::state::write(&crate::state::path("appearance.toml")?, self)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Group {
    Basic,
    Dopamine,
    Tibetan,
}

impl Group {
    pub fn themes(self) -> &'static [ThemeMode] {
        use ThemeMode::*;
        match self {
            Self::Basic => &[Day, Night],
            Self::Dopamine => &[Persimmon, Lime, Strawberry, Pool, Mango, MidnightBlue],
            Self::Tibetan => &[Chalk, Ochre, Mist, Clay, Sage, Lapis],
        }
    }
    pub fn label(self, lang: Language) -> &'static str {
        match self {
            Self::Basic => lang.ui_text("基础", "Basics"),
            Self::Dopamine => lang.ui_text("多巴胺", "Dopamine"),
            Self::Tibetan => lang.ui_text("藏地配色", "Tibetan palette"),
        }
    }
}

pub(super) const fn rgb(value: u32) -> Color32 {
    Color32::from_rgb((value >> 16) as u8, (value >> 8) as u8, value as u8)
}

struct Preset {
    group: Group,
    zh: &'static str,
    en: &'static str,
    // Reading background, toolbar, primary accent and secondary accent.
    colors: [u32; 4],
}

impl ThemeMode {
    fn preset(self) -> Preset {
        use Group::*;
        let (group, zh, en, colors) = match self {
            Self::Day => (
                Basic,
                "日间",
                "Daylight",
                [0xeaeff5, 0xf8fafc, 0x0284c7, 0xffffff],
            ),
            Self::Night => (
                Basic,
                "夜间",
                "Night",
                [0x0b0e14, 0x11151e, 0x38bdf8, 0x1b2230],
            ),
            Self::Persimmon => (
                Dopamine,
                "柿橙汽水",
                "Persimmon soda",
                [0xffd6ad, 0xfff2dd, 0xae4318, 0xc5db38],
            ),
            Self::Lime => (
                Dopamine,
                "青柠冰沙",
                "Lime sorbet",
                [0xd8ec97, 0x254b2c, 0x375c28, 0xe9f953],
            ),
            Self::Strawberry => (
                Dopamine,
                "草莓乳酪",
                "Strawberry cream",
                [0xff9cc1, 0xfff1e8, 0x89113c, 0xfff1e8],
            ),
            Self::Pool => (
                Dopamine,
                "海盐泳池",
                "Poolside aqua",
                [0x48e7d2, 0xd8fff2, 0x00575d, 0xd8fff2],
            ),
            Self::Mango => (
                Dopamine,
                "芒果金",
                "Mango gold",
                [0xffce35, 0x402439, 0x693021, 0xffe8a1],
            ),
            Self::MidnightBlue => (
                Dopamine,
                "午夜蓝",
                "Midnight blue",
                [0x262e9e, 0xdce4ff, 0xd4ff78, 0x293286],
            ),
            Self::Chalk => (
                Tibetan,
                "暖壁白",
                "Warm chalk",
                [0xefe1ce, 0xeee0c9, 0x123b6e, 0xb67b2d],
            ),
            Self::Ochre => (
                Tibetan,
                "黄土金",
                "Golden ochre",
                [0xefcc90, 0xe5bd7c, 0x805013, 0xa9621a],
            ),
            Self::Mist => (
                Tibetan,
                "烟石青",
                "Mineral mist",
                [0xbac5d1, 0xb4c0ca, 0x173f69, 0xffeace],
            ),
            Self::Clay => (
                Tibetan,
                "浅朱砂",
                "Pale cinnabar",
                [0xe5b8a3, 0xe1ac94, 0x812c1e, 0xf1dec6],
            ),
            Self::Sage => (
                Tibetan,
                "灰叶绿",
                "Muted sage",
                [0xc8c9ae, 0xbfc2a2, 0x475331, 0xe8d5ac],
            ),
            Self::Lapis => (
                Tibetan,
                "夜石青",
                "Night lapis",
                [0x233e5c, 0x1b324e, 0xf4e8d3, 0xbd8e43],
            ),
        };
        Preset {
            group,
            zh,
            en,
            colors,
        }
    }
    pub(super) fn group(self) -> Group {
        self.preset().group
    }
    pub(super) fn label(self, lang: Language) -> &'static str {
        let preset = self.preset();
        lang.ui_text(preset.zh, preset.en)
    }
    pub(super) fn swatches(self) -> [Color32; 3] {
        let [canvas, _, accent, detail] = self.preset().colors.map(rgb);
        [canvas, accent, detail]
    }
    pub fn palette(self) -> Palette {
        match self {
            Self::Day => DAY_PALETTE,
            Self::Night => NIGHT_PALETTE,
            _ => {
                let [canvas, bar, accent, _] = self.preset().colors.map(rgb);
                colored(canvas, bar, accent)
            }
        }
    }
    // Several bright themes pair a light canvas with a dark-colored toolbar.
    pub fn bar_palette(self) -> Palette {
        let p = self.palette();
        if p.dark == is_dark(p.surface_bar) {
            return p;
        }
        colored(p.surface_bar, p.surface_bar, self.swatches()[2])
    }
}

fn is_dark(color: Color32) -> bool {
    u32::from(color.r()) * 299 + u32::from(color.g()) * 587 + u32::from(color.b()) * 114 < 126_000
}

fn colored(canvas: Color32, bar: Color32, accent: Color32) -> Palette {
    let dark = is_dark(canvas);
    let base = if dark { NIGHT_PALETTE } else { DAY_PALETTE };
    let ink = if dark { rgb(0xf7f1e8) } else { rgb(0x242525) };
    let paper = canvas.lerp_to_gamma(if dark { rgb(0x28212b) } else { rgb(0xfffcf7) }, 0.6);
    let mix = |t| paper.lerp_to_gamma(ink, t);
    Palette {
        dark,
        canvas_bg: canvas,
        surface_bar: bar,
        surface_panel: paper,
        surface_control: mix(0.07),
        surface_popup: paper,
        border_subtle: mix(0.16),
        border_control: mix(0.30),
        border_hover: mix(0.52),
        text_primary: ink,
        text_secondary: mix(0.80),
        text_muted: mix(0.69),
        hover_bg: mix(0.10),
        active_bg: mix(0.18),
        accent,
        accent_text: accent,
        selected_bg: paper.lerp_to_gamma(accent, 0.16),
        selected_hover_bg: paper.lerp_to_gamma(accent, 0.24),
        selected_border: accent,
        overlay_accent: if dark { accent } else { rgb(0xffedcf) },
        ..base
    }
}
