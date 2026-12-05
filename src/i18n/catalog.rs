use super::Language;
use std::{collections::HashMap, sync::LazyLock};

struct Translation {
    logical: String,
    display: Option<String>,
}
type Catalog = HashMap<String, Translation>;

fn parse(source: &str, rtl: bool) -> Catalog {
    let messages: HashMap<String, String> =
        toml::from_str(source).expect("valid embedded language catalog");
    messages
        .into_iter()
        .map(|(key, logical)| {
            let display = rtl.then(|| super::bidi::for_display(&logical));
            (key, Translation { logical, display })
        })
        .collect()
}

macro_rules! catalog {
    ($name:literal, $rtl:expr) => {{
        static DATA: LazyLock<Catalog> =
            LazyLock::new(|| parse(include_str!(concat!($name, ".toml")), $rtl));
        &*DATA
    }};
}

pub(super) fn lookup(language: Language, key: &str, display: bool) -> Option<&'static str> {
    let messages = match language {
        Language::Tibetan => catalog!("bo", false),
        Language::Uyghur => catalog!("ug", true),
        Language::Kazakh => catalog!("kk-Arab", true),
        Language::KoreanChina => catalog!("ko-CN", false),
        Language::KoreanNorth => catalog!("ko-KP", false),
        Language::KoreanSouth => catalog!("ko-KR", false),
        Language::Yi => catalog!("ii", false),
        Language::Zhuang => catalog!("za", false),
        Language::MongolianCyrillic => catalog!("mn-Cyrl", false),
        Language::Japanese => catalog!("ja", false),
        Language::TraditionalChinese => catalog!("zh-Hant", false),
        Language::Indonesian => catalog!("id", false),
        Language::Malay => catalog!("ms", false),
        Language::Thai => catalog!("th", false),
        Language::Vietnamese => catalog!("vi", false),
        Language::Filipino => catalog!("fil", false),
        Language::Burmese => catalog!("my", false),
        Language::Khmer => catalog!("km", false),
        Language::Lao => catalog!("lo", false),
        Language::EnglishSingapore => catalog!("en-SG", false),
        Language::ChineseSingapore => catalog!("zh-SG", false),
        Language::MalayBrunei => catalog!("ms-BN", false),
        Language::Chinese | Language::English => return None,
    };
    messages.get(key).map(|t| {
        if display {
            t.display.as_deref().unwrap_or(&t.logical)
        } else {
            &t.logical
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Color32, Context, FontId};

    #[test]
    fn all_translations_preserve_parameters_and_render_with_bundled_fonts() {
        let reference = parse(include_str!("bo.toml"), false);
        let ctx = Context::default();
        crate::theme::install_fonts(&ctx, Language::default());
        let _ = ctx.run_ui(Default::default(), |ui| {
            let font = FontId::proportional(14.0);
            for (lang, label) in Language::MENU {
                if matches!(lang, Language::Chinese | Language::English) {
                    continue;
                }
                for key in reference.keys() {
                    let value = match lang {
                        Language::EnglishSingapore
                        | Language::ChineseSingapore
                        | Language::MalayBrunei => lang.text(key, key),
                        _ => lookup(lang, key, false).expect("missing catalog entry"),
                    };
                    assert!(!value.trim().is_empty(), "{label}: {key}");
                    let args = ["file{1}.dcm".into(), "17".into(), "42".into()];
                    let text = lang.format(key, key, &args);
                    for (index, arg) in args.iter().enumerate() {
                        let token = format!("{{{index}}}");
                        assert_eq!(
                            value.matches(&token).count(),
                            key.matches(&token).count(),
                            "{label}: {key}"
                        );
                        if key.contains(&token) {
                            assert!(text.contains(arg));
                        }
                    }
                    let display = lang.display(&text);
                    ui.fonts_mut(|fonts| {
                        for ch in display
                            .chars()
                            .chain(label.chars())
                            .filter(|ch| !ch.is_whitespace())
                        {
                            assert!(
                                fonts.has_glyph(&font, ch),
                                "{label}: missing {ch:?} in {key}"
                            );
                        }
                    });
                    let galley = ui.painter().layout_no_wrap(
                        display.into_owned(),
                        font.clone(),
                        Color32::WHITE,
                    );
                    assert!(galley.size().x > 0.0, "{label}: {key}");
                }
            }
        });
    }
}
