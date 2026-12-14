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
                [0xebe8e2, 0xf7f5f0, 0xb56914, 0xf9eed8],
            ),
            Self::Night => (
                Basic,
                "夜间",
                "Night",
                [0x171614, 0x23211e, 0xe5a935, 0x382e1d],
            ),
            Self::Persimmon => (
                Dopamine,
                "柿橙汽水",
                "Persimmon soda",
                [0xf6dfc6, 0xfdf6ec, 0xc44d22, 0xdfa234],
            ),
            Self::Lime => (
                Dopamine,
                "青柠冰沙",
                "Lime sorbet",
                [0xe4f0c5, 0x1e3a2c, 0x2f6840, 0xcde35b],
            ),
            Self::Strawberry => (
                Dopamine,
                "草莓乳酪",
                "Strawberry cream",
                [0xf6d5df, 0xfdf6f2, 0xa82652, 0xe89ab5],
            ),
            Self::Pool => (
                Dopamine,
                "海盐泳池",
                "Poolside aqua",
                [0xbfeae4, 0xedfbf8, 0x0f636b, 0x4ec2b8],
            ),
            Self::Mango => (
                Dopamine,
                "芒果金",
                "Mango gold",
                [0xf6dc8a, 0x321f2d, 0x7c3d1e, 0xf5c445],
            ),
            Self::MidnightBlue => (
                Dopamine,
                "午夜蓝",
                "Midnight blue",
                [0x1b2454, 0x131a40, 0xdce87a, 0x7f9cf5],
            ),
            Self::Chalk => (
                Tibetan,
                "暖壁白",
                "Warm chalk",
                [0xf3eadb, 0xe7dbc7, 0x1d4473, 0xb88234],
            ),
            Self::Ochre => (
                Tibetan,
                "黄土金",
                "Golden ochre",
                [0xecdab8, 0xe0c592, 0x784518, 0xba6f2a],
            ),
            Self::Mist => (
                Tibetan,
                "烟石青",
                "Mineral mist",
                [0xd6e0e8, 0xc5d2dc, 0x1e4b75, 0xc49566],
            ),
            Self::Clay => (
                Tibetan,
                "浅朱砂",
                "Pale cinnabar",
                [0xecd5c8, 0xdfc1b0, 0x8f2d22, 0xcfa26c],
            ),
            Self::Sage => (
                Tibetan,
                "灰叶绿",
                "Muted sage",
                [0xd9e0d1, 0xcad3bf, 0x3b5239, 0xb8995e],
            ),
            Self::Lapis => (
                Tibetan,
                "夜石青",
                "Night lapis",
                [0x192d45, 0x132338, 0xdeb466, 0xefe3cd],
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
    let ink = if dark {
        canvas.lerp_to_gamma(rgb(0xfaf6ee), 0.90)
    } else {
        canvas.lerp_to_gamma(rgb(0x141210), 0.88)
    };
    let paper = if dark {
        canvas.lerp_to_gamma(rgb(0xf4efe6), 0.09)
    } else {
        canvas.lerp_to_gamma(rgb(0xfffdf9), 0.62)
    };
    let mix = |t| paper.lerp_to_gamma(ink, t);
    let accent_text = if dark {
        accent.lerp_to_gamma(rgb(0xfffaf0), 0.14)
    } else {
        accent.lerp_to_gamma(ink, 0.12)
    };
    Palette {
        dark,
        canvas_bg: canvas,
        surface_bar: bar,
        surface_panel: paper,
        surface_control: mix(if dark { 0.08 } else { 0.055 }),
        surface_popup: paper,
        border_subtle: mix(if dark { 0.14 } else { 0.12 }),
        border_control: mix(if dark { 0.24 } else { 0.21 }),
        border_hover: mix(if dark { 0.42 } else { 0.38 }),
        text_primary: ink,
        text_secondary: mix(0.72),
        text_muted: mix(0.50),
        hover_bg: mix(if dark { 0.11 } else { 0.08 }),
        active_bg: mix(if dark { 0.18 } else { 0.14 }),
        accent,
        accent_text,
        selected_bg: paper.lerp_to_gamma(accent, if dark { 0.20 } else { 0.14 }),
        selected_hover_bg: paper.lerp_to_gamma(accent, if dark { 0.28 } else { 0.21 }),
        selected_border: paper.lerp_to_gamma(accent, if dark { 0.62 } else { 0.56 }),
        overlay_accent: if dark {
            accent.lerp_to_gamma(rgb(0xfffaf0), 0.18)
        } else {
            rgb(0xf6cc6c)
        },
        ..base
    }
}
