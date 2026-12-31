//! Per-account files on this device: preferences, unsent progress, roles and offline chapters.

use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const ADMIN: &str = "reader";
/// Folder used while signed out; never a valid account name.
pub const GUEST: &str = ".guest";
/// Same limit as the web reader's offline cache.
const MAX_CACHED: usize = 40;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub chapter_id: String,
    pub chapter_number: i64,
    pub character_position: usize,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct State {
    pub preferences: Map<String, Value>,
    /// Preference changes the API has not confirmed yet.
    pub pending: Map<String, Value>,
    /// Progress the API has not confirmed yet, by book.
    pub progress: BTreeMap<String, Progress>,
    /// Chosen role by book, then by lowercase speaker name.
    pub cast: BTreeMap<String, BTreeMap<String, String>>,
    pub focus_hint_seen: bool,
}

pub struct Store {
    directory: PathBuf,
    pub state: State,
}

pub fn valid_account(name: &str) -> bool {
    (3..=32).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_'))
}

pub fn root() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join("GacSachReader")
}

/// Account used last time on this device; empty after signing out.
pub fn last_account(root: &Path) -> String {
    match fs::read_to_string(root.join("account.txt")) {
        Ok(name) if name.is_empty() || valid_account(&name) => name,
        _ => ADMIN.into(),
    }
}

pub fn remember_account(root: &Path, name: &str) {
    let _ = write(&root.join("account.txt"), name.as_bytes());
}

/// Replaces the file in one step, so a crash never leaves half of it.
fn write(path: &Path, content: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension("tmp");
    let mut file = fs::File::create(&temporary)?;
    file.write_all(content)?;
    file.sync_all()?;
    drop(file);
    fs::rename(temporary, path)
}

impl Store {
    /// `account` must be [`GUEST`] or satisfy [`valid_account`], because it becomes a folder name.
    pub fn open(root: &Path, account: &str) -> Self {
        let directory = root.join("accounts").join(account);
        let state = fs::read(directory.join("state.json"))
            .ok()
            .and_then(|content| serde_json::from_slice(&content).ok())
            .unwrap_or_default();
        Self { directory, state }
    }

    pub fn save(&self) {
        if let Ok(content) = serde_json::to_vec_pretty(&self.state) {
            let _ = write(&self.directory.join("state.json"), &content);
        }
    }

    pub fn cache(&self) -> Cache {
        Cache(self.directory.join("offline"))
    }

    /// Keeps the furthest position until the API confirms it.
    pub fn queue_progress(&mut self, book: &str, next: Progress) {
        let further = self.state.progress.get(book).is_none_or(|old| {
            (next.chapter_number, next.character_position)
                > (old.chapter_number, old.character_position)
        });
        if further {
            self.state.progress.insert(book.into(), next);
            self.save();
        }
    }

    pub fn confirm_progress(&mut self, book: &str, sent: &Progress) {
        if self.state.progress.get(book) == Some(sent) {
            self.state.progress.remove(book);
            self.save();
        }
    }
}

/// API replies kept for reading without a connection.
#[derive(Clone)]
pub struct Cache(PathBuf);

impl Cache {
    fn file(&self, path: &str) -> PathBuf {
        self.0
            .join(format!("{}.json", path.trim_matches('/').replace('/', "~")))
    }

    pub fn put(&self, path: &str, body: &[u8]) {
        if write(&self.file(path), body).is_err() {
            return;
        }
        let mut files = self.files();
        // A chapter is unusable without its book, so only chapters are dropped.
        files.retain(|(path, _)| path.to_string_lossy().contains("~chapters~"));
        files.sort_by_key(|(_, time)| std::cmp::Reverse(*time));
        for (old, _) in files.into_iter().skip(MAX_CACHED) {
            let _ = fs::remove_file(old);
        }
    }

    pub fn get(&self, path: &str) -> Option<Vec<u8>> {
        fs::read(self.file(path)).ok()
    }

    fn files(&self) -> Vec<(PathBuf, SystemTime)> {
        fs::read_dir(&self.0)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| Some((entry.path(), entry.metadata().ok()?.modified().ok()?)))
            .collect()
    }

    /// Book and chapter ids of every saved chapter.
    pub fn chapters(&self) -> Vec<(String, String)> {
        self.files()
            .into_iter()
            .filter_map(|(path, _)| {
                let name = path.file_stem()?.to_str()?.to_owned();
                match name.split('~').collect::<Vec<_>>()[..] {
                    ["books", book, "chapters", chapter] => Some((book.into(), chapter.into())),
                    _ => None,
                }
            })
            .collect()
    }

    pub fn remove_book(&self, book: &str) {
        for (path, _) in self.files() {
            let name = path.file_stem().and_then(|name| name.to_str());
            if name.is_some_and(|name| name == "books" || name.split('~').any(|part| part == book))
            {
                let _ = fs::remove_file(path);
            }
        }
    }

    pub fn clear(&self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub struct Folder(pub PathBuf);

    impl Folder {
        pub fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("gs-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            Self(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn progress(chapter_number: i64, character_position: usize) -> Progress {
        Progress {
            chapter_id: format!("c{chapter_number}"),
            chapter_number,
            character_position,
        }
    }

    #[test]
    fn keeps_the_furthest_unsent_progress_on_disk() {
        let folder = Folder::new("progress");
        let mut store = Store::open(&folder.0, ADMIN);
        store.queue_progress("b", progress(2, 10));
        store.queue_progress("b", progress(1, 500));
        store.queue_progress("b", progress(2, 40));
        store.confirm_progress("b", &progress(2, 10));
        let mut store = Store::open(&folder.0, ADMIN);
        assert_eq!(store.state.progress["b"], progress(2, 40));
        store.confirm_progress("b", &progress(2, 40));
        assert!(Store::open(&folder.0, ADMIN).state.progress.is_empty());
    }

    #[test]
    fn offline_cache_is_bounded_and_removable() {
        let folder = Folder::new("cache");
        let cache = Store::open(&folder.0, "an_na").cache();
        for index in 0..MAX_CACHED + 5 {
            cache.put(&format!("/books/b1/chapters/c{index}"), b"{}");
        }
        assert_eq!(cache.chapters().len(), MAX_CACHED);
        cache.put("/books/b2/chapters/c1", b"{}");
        cache.remove_book("b1");
        assert_eq!(cache.chapters(), [("b2".to_owned(), "c1".to_owned())]);
        cache.clear();
        assert!(cache.get("/books/b2/chapters/c1").is_none());
    }

    #[test]
    fn account_names_are_safe_folder_names() {
        assert!(valid_account("an_na-1"));
        for name in ["", "ab", "..", "a/b", "Reader", "-abc", "a.b.c"] {
            assert!(!valid_account(name), "{name}");
        }
    }
}
