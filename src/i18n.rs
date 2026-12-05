mod bidi;
mod catalog;
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, cell::Cell, fmt};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Language {
    Chinese,
    #[default]
    English,
    Tibetan,
    Uyghur,
    Kazakh,
    KoreanChina,
    KoreanNorth,
    KoreanSouth,
    Yi,
    Zhuang,
    Japanese,
    TraditionalChinese,
    Indonesian,
    Malay,
    Thai,
    Vietnamese,
    Filipino,
    Burmese,
    Khmer,
    Lao,
    EnglishSingapore,
    ChineseSingapore,
    MalayBrunei,
    MongolianCyrillic,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
pub struct LanguagePreference {
    pub language: Language,
}

impl LanguagePreference {
    pub fn load() -> anyhow::Result<Self> {
        crate::state::read(&crate::state::path("language.toml")?)
    }

    pub fn save(&self) -> anyhow::Result<()> {
        crate::state::write(&crate::state::path("language.toml")?, self)
    }
}

impl Language {
    // Chinese and English first, then by base language code. Keep variants together.
    pub const MENU: [(Self, &'static str); 24] = [
        (Self::Chinese, "简体中文"),
        (Self::TraditionalChinese, "繁體中文"),
        (Self::ChineseSingapore, "华语（新加坡）"),
        (Self::English, "English (US)"),
        (Self::EnglishSingapore, "English (Singapore)"),
        (Self::Tibetan, "བོད་ཡིག"),
        (Self::Filipino, "Filipino"),
        (Self::Indonesian, "Bahasa Indonesia"),
        (Self::Yi, "ꆈꌠꁱꂷ"),
        (Self::Japanese, "日本語"),
        (Self::Kazakh, "قازاقشا"),
        (Self::Khmer, "ខ្មែរ"),
        (Self::KoreanChina, "중국 조선어"),
        (Self::KoreanNorth, "조선문화어"),
        (Self::KoreanSouth, "한국어 (표준어)"),
        (Self::Lao, "ລາວ"),
        (Self::MongolianCyrillic, "Монгол хэл (кирилл)"),
        (Self::Malay, "Bahasa Melayu"),
        (Self::MalayBrunei, "Bahasa Melayu (Brunei)"),
        (Self::Burmese, "မြန်မာဘာသာ"),
        (Self::Thai, "ไทย"),
        (Self::Uyghur, "ئۇيغۇرچە"),
        (Self::Vietnamese, "Tiếng Việt"),
        (Self::Zhuang, "Vahcuengh"),
    ];

    pub fn text<'a>(self, chinese: &'a str, english: &'a str) -> &'a str {
        match self {
            Self::Chinese => chinese,
            Self::English => english,
            Self::ChineseSingapore => catalog::lookup(self, english, false).unwrap_or(chinese),
            Self::MalayBrunei => catalog::lookup(self, english, false)
                .unwrap_or_else(|| Self::Malay.text(chinese, english)),
            _ => catalog::lookup(self, english, false).unwrap_or(english),
        }
    }

    pub fn ui_text<'a>(self, chinese: &'a str, english: &'a str) -> &'a str {
        if matches!(self, Self::Uyghur | Self::Kazakh) {
            catalog::lookup(self, english, true).unwrap_or(english)
        } else {
            self.text(chinese, english)
        }
    }

    pub fn display(self, text: &str) -> Cow<'_, str> {
        if matches!(self, Self::Uyghur | Self::Kazakh) {
            Cow::Owned(bidi::for_display(text))
        } else {
            Cow::Borrowed(text)
        }
    }

    pub fn format_ui(self, chinese: &str, english: &str, args: &[String]) -> String {
        let value = self.format(chinese, english, args);
        if matches!(self, Self::Uyghur | Self::Kazakh) {
            bidi::for_display(&value)
        } else {
            value
        }
    }

    pub fn format(self, chinese: &str, english: &str, args: &[String]) -> String {
        let mut template = self.text(chinese, english);
        let mut output = String::new();
        while let Some((prefix, tail)) = template.split_once('{') {
            output.push_str(prefix);
            let (index, rest) = tail
                .split_once('}')
                .expect("closed translation placeholder");
            let value = &args[index.parse::<usize>().expect("numeric placeholder")];
            // Keep a path's leading slash and punctuation inside its own bidi run.
            if matches!(self, Self::Uyghur | Self::Kazakh) && value.contains(['/', '\\']) {
                output.push('\u{2068}');
                output.push_str(value);
                output.push('\u{2069}');
            } else {
                output.push_str(value);
            }
            template = rest;
        }
        output.push_str(template);
        output
    }

    fn io_message(self, kind: std::io::ErrorKind) -> Option<&'static str> {
        use std::io::ErrorKind;
        let (zh, en) = match kind {
            ErrorKind::NotFound => ("文件或文件夹不存在", "File or folder not found"),
            ErrorKind::PermissionDenied => ("没有访问权限", "Permission denied"),
            ErrorKind::AlreadyExists => ("文件已存在", "File already exists"),
            ErrorKind::NotADirectory => ("路径不是文件夹", "Not a directory"),
            _ => return None,
        };
        Some(self.text(zh, en))
    }

    /// Error chains format their context through Display, including on worker threads.
    pub fn diagnostic(self, error: &anyhow::Error) -> String {
        let previous = DISPLAY_LANGUAGE.replace(self);
        let result = error
            .chain()
            .map(|cause| {
                if let Some(io) = cause.downcast_ref::<std::io::Error>()
                    && let Some(code) = io.raw_os_error()
                    && let Some(message) = self.io_message(io.kind())
                {
                    return format!("{message} (OS {code})");
                }
                cause.to_string()
            })
            .collect::<Vec<_>>()
            .join(": ");
        DISPLAY_LANGUAGE.set(previous);
        result
    }
}

thread_local! {
    static DISPLAY_LANGUAGE: Cell<Language> = const { Cell::new(Language::English) };
}

type Label = Cow<'static, str>;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Text {
    Verbatim(Label),
    Localized(&'static str, &'static str),
    Composed(Box<[String; Language::MENU.len()]>),
}

impl Text {
    pub fn pair(zh: &'static str, en: &'static str) -> Self {
        Self::Localized(zh, en)
    }

    pub fn literal(text: impl Into<Label>) -> Self {
        Self::Verbatim(text.into())
    }

    pub fn get(&self, language: Language) -> &str {
        match self {
            Self::Verbatim(text) => text,
            Self::Localized(zh, en) => language.text(zh, en),
            Self::Composed(values) => &values[language as usize],
        }
    }

    pub fn image_error(error: anyhow::Error) -> Self {
        let error = error.context(Self::pair(
            "影像文件无法读取",
            "Couldn’t read the image file",
        ));
        Self::compose(|lang| lang.diagnostic(&error))
    }

    pub fn template(zh: &str, en: &str, args: &[String]) -> Self {
        Self::compose(|lang| lang.format(zh, en, args))
    }

    pub fn compose(f: impl Fn(Language) -> String) -> Self {
        let mut values = std::array::from_fn(|_| String::new());
        for (language, _) in Language::MENU {
            values[language as usize] = f(language);
        }
        Self::Composed(Box::new(values))
    }
}

impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.get(DISPLAY_LANGUAGE.get()))
    }
}

impl std::error::Error for Text {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_preference_defaults_to_english_and_restores_every_selection() -> anyhow::Result<()>
    {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("language.toml");
        assert_eq!(
            crate::state::read::<LanguagePreference>(&path)?.language,
            Language::English
        );
        for (language, _) in Language::MENU {
            crate::state::write(&path, &LanguagePreference { language })?;
            assert_eq!(
                crate::state::read::<LanguagePreference>(&path)?.language,
                language
            );
        }
        Ok(())
    }

    #[test]
    fn korean_variants_select_their_own_catalog_for_ui_and_composed_messages() {
        let action = Text::compose(|lang| lang.ui_text("缩略图", "Thumbnail").to_owned());
        for (lang, expected) in [
            (Language::KoreanChina, "축소 영상"),
            (Language::KoreanNorth, "축소화상"),
            (Language::KoreanSouth, "축소판"),
        ] {
            assert_eq!(lang.ui_text("缩略图", "Thumbnail"), expected);
            assert_eq!(action.get(lang), expected);
            let error = anyhow::Error::msg(action.clone());
            assert_eq!(lang.diagnostic(&error), expected);
        }
    }

    #[test]
    fn regional_choices_apply_overrides_and_inherit_their_base_language() {
        for (lang, local, read_only) in [
            (
                Language::EnglishSingapore,
                "Colour space",
                "Local files · Read-only",
            ),
            (Language::ChineseSingapore, "色彩空间", "本机文件 · 只读"),
            (
                Language::MalayBrunei,
                "Ruang warna",
                "Fail tempatan · Baca sahaja",
            ),
        ] {
            assert_eq!(lang.ui_text("色彩空间", "Color space"), local);
            assert_eq!(
                lang.ui_text("本地 · 只读", "Local files · Read-only"),
                read_only
            );
        }
    }

    #[test]
    fn file_errors_localize_the_cause_and_preserve_the_absolute_path() {
        let path = "/scans/scan-{1}-17.dcm";
        let error = anyhow::Error::new(std::io::Error::from_raw_os_error(2)).context(
            Text::template("无法访问 {0}", "Couldn’t access {0}", &[path.into()]),
        );
        for (lang, _) in Language::MENU {
            let message = lang.diagnostic(&error);
            assert!(message.contains(lang.text("文件或文件夹不存在", "File or folder not found")));
            assert!(lang.display(&message).contains(path));
            assert!(message.contains("OS 2"));
        }
    }

    #[test]
    fn switching_language_preserves_error_details_and_source_text() {
        let source_name = "肺窗";
        let error = anyhow::Error::msg(Text::literal(source_name))
            .context(Text::pair("图块读取失败", "Couldn’t load image tile"));
        assert_eq!(
            Language::English.diagnostic(&error),
            "Couldn’t load image tile: 肺窗"
        );
        assert_eq!(Language::Chinese.diagnostic(&error), "图块读取失败: 肺窗");
    }
}
