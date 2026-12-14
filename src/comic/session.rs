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

#[derive(Deserialize, Serialize)]
#[serde(default)]
pub struct Session {
    pub active: Option<PathBuf>,
    books: Vec<Bookmark>,
    pub record_history: bool,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            active: None,
            books: Vec::new(),
            record_history: true,
        }
    }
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
    pub fn has_history(&self) -> bool {
        self.active.is_some() || !self.books.is_empty()
    }
    pub fn set_record_history(&mut self, enabled: bool) -> bool {
        if self.record_history == enabled {
            return false;
        }
        self.record_history = enabled;
        true
    }
    pub fn clear(&mut self) -> bool {
        if !self.has_history() {
            return false;
        }
        self.active = None;
        self.books.clear();
        true
    }
    pub fn record(&mut self, b: Bookmark) -> bool {
        if !self.record_history {
            return false;
        }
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

    #[test]
    fn disabling_and_clearing_reading_history_persists_across_reloads() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("session.toml");

        // Legacy session files without `record_history` default to recording enabled.
        std::fs::write(&path, "books = []\n")?;
        let mut session = Session::load(&path)?;
        assert!(session.record_history);
        assert!(!session.has_history());
        assert!(!session.clear());

        let first = Bookmark {
            root: "A".into(),
            page: "1.png".into(),
            ..Default::default()
        };
        let second = Bookmark {
            root: "B".into(),
            page: "2.png".into(),
            ..Default::default()
        };
        assert!(session.record(first.clone()));
        assert!(session.has_history());

        assert!(session.set_record_history(false));
        assert!(!session.set_record_history(false));
        assert!(!session.record(second));
        assert_eq!(session.recent_books().collect::<Vec<_>>(), [&first]);

        session.save(&path)?;
        let mut restored = Session::load(&path)?;
        assert!(!restored.record_history);
        assert!(restored.has_history());

        assert!(restored.clear());
        assert!(!restored.has_history());
        assert!(!restored.record_history);
        restored.save(&path)?;

        let cleared = Session::load(&path)?;
        assert!(!cleared.record_history);
        assert!(!cleared.has_history());
        assert!(cleared.active.is_none());
        assert_eq!(cleared.recent_books().count(), 0);
        Ok(())
    }
}
