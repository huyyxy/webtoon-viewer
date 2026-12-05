use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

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

impl Session {
    pub fn load(path: &Path) -> Result<Self> {
        crate::state::read(path)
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
        crate::state::write(path, self)
    }
}
