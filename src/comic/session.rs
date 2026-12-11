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
    pub fn recent_books(&self) -> impl Iterator<Item = &Bookmark> {
        self.books.iter().rev()
    }
    pub fn record(&mut self, b: Bookmark) -> bool {
        if self.active.as_ref() == Some(&b.root) && self.books.last() == Some(&b) {
            return false;
        }
        self.active = Some(b.root.clone());
        if let Some(last) = self.books.last_mut().filter(|old| old.root == b.root) {
            *last = b;
        } else {
            self.books.retain(|old| old.root != b.root);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reopening_a_book_moves_its_saved_position_to_the_front() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("session.toml");
        let mut session = Session::default();
        let first = Bookmark {
            root: "A".into(),
            page: "5.png".into(),
            fraction: 0.4,
            ..Default::default()
        };
        let second = Bookmark {
            root: "B".into(),
            ..Default::default()
        };
        session.record(first.clone());
        session.record(second.clone());
        assert!(session.record(first.clone()));
        assert!(!session.record(first.clone()));
        assert!(session.close(&first.root));
        session.save(&path)?;
        let restored = Session::load(&path)?;
        assert!(restored.active.is_none());
        assert_eq!(
            restored.recent_books().collect::<Vec<_>>(),
            [&first, &second]
        );
        Ok(())
    }
}
