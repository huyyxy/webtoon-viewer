use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Clone, Default, Debug, PartialEq, Deserialize, Serialize)]
pub struct Bookmark {
    pub root: PathBuf,
    pub chapter: PathBuf,
    pub page: PathBuf,
    pub fraction: f32,
}

#[derive(Default, Deserialize, Serialize)]
pub struct Session {
    pub active: Option<PathBuf>,
    books: Vec<Bookmark>,
}

pub fn location() -> Result<PathBuf> {
    #[cfg(target_os = "macos")]
    let base = std::env::home_dir().map(|p| p.join("Library/Application Support"));
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|p| p.join(".local/state")));
    Ok(base
        .context(crate::i18n::Text::pair(
            "缺少应用数据目录",
            "Missing application data directory",
        ))?
        .join("webtoon-viewer/session.toml"))
}

impl Session {
    pub fn load(path: &Path) -> Result<Self> {
        match fs::read_to_string(path) {
            Ok(s) => Ok(toml::from_str(&s)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }
    pub fn bookmark(&self, root: &Path) -> Option<&Bookmark> {
        self.books.iter().find(|b| b.root == root)
    }
    pub fn record(&mut self, b: Bookmark) -> bool {
        if self.active.as_ref() == Some(&b.root) && self.bookmark(&b.root) == Some(&b) {
            return false;
        }
        self.active = Some(b.root.clone());
        if let Some(old) = self.books.iter_mut().find(|old| old.root == b.root) {
            *old = b;
        } else {
            self.books.push(b);
        }
        true
    }
    pub fn close(&mut self, root: &Path) -> bool {
        self.active.take_if(|path| path == root).is_some()
    }
    pub fn save(&self, path: &Path) -> Result<()> {
        let dir = path.parent().context(crate::i18n::Text::pair(
            "进度文件路径无效",
            "Invalid session path",
        ))?;
        fs::create_dir_all(dir)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        tmp.write_all(toml::to_string(self)?.as_bytes())?;
        tmp.as_file().sync_all()?;
        tmp.persist(path)?;
        Ok(())
    }
}
