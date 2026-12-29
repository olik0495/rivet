//! Saved copies of what was last seen, for when the network or the free tier
//! is unavailable. Cleared on logout.
use rusqlite::{Connection, OptionalExtension, params};
use std::{path::Path, sync::Mutex, time::SystemTime};

const KEEP: i64 = 150;
const KEEP_PICTURES: i64 = 300;
const KEEP_STICKERS: i64 = 400;

pub struct Cache(Mutex<Connection>);

fn now() -> i64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

impl Cache {
    /// Falls back to memory when the file can't be opened: losing the cache is
    /// never a reason to stop working.
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        let db = Connection::open(path).or_else(|_| Connection::open_in_memory())?;
        db.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;
             CREATE TABLE IF NOT EXISTS pages (key TEXT PRIMARY KEY, json TEXT NOT NULL, saved_at INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS pictures (id INTEGER PRIMARY KEY, jpeg TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS stickers (n INTEGER PRIMARY KEY, id TEXT NOT NULL UNIQUE, data TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS made (hash TEXT PRIMARY KEY, body TEXT NOT NULL, made_at INTEGER NOT NULL);",
        )?;
        Ok(Self(Mutex::new(db)))
    }

    fn with<T>(&self, work: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Option<T> {
        let db = self.0.lock().unwrap_or_else(|e| e.into_inner());
        work(&db).map_err(|e| eprintln!("cache: {e}")).ok()
    }

    pub fn put(&self, key: &str, json: &str) {
        self.with(|db| {
            db.execute("INSERT OR REPLACE INTO pages (key, json, saved_at) VALUES (?1, ?2, ?3)", params![key, json, now()])?;
            db.execute(
                "DELETE FROM pages WHERE key NOT IN (SELECT key FROM pages ORDER BY saved_at DESC, rowid DESC LIMIT ?1)",
                [KEEP],
            )
        });
    }

    /// The saved text and when it was saved.
    pub fn get(&self, key: &str) -> Option<(String, i64)> {
        self.with(|db| {
            db.query_row("SELECT json, saved_at FROM pages WHERE key = ?1", [key], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()
        })
        .flatten()
    }

    pub fn clear(&self) {
        self.with(|db| {
            db.execute_batch("DELETE FROM pages; DELETE FROM pictures; DELETE FROM stickers; DELETE FROM made;")
        });
    }

    /// Profile pictures. An id always means the same picture.
    pub fn picture(&self, id: i64) -> Option<String> {
        self.with(|db| db.query_row("SELECT jpeg FROM pictures WHERE id = ?1", [id], |r| r.get(0)).optional()).flatten()
    }

    pub fn keep_picture(&self, id: i64, jpeg: &str) {
        self.with(|db| {
            db.execute("INSERT OR REPLACE INTO pictures (id, jpeg) VALUES (?1, ?2)", params![id, jpeg])?;
            db.execute(
                "DELETE FROM pictures WHERE id NOT IN (SELECT id FROM pictures ORDER BY id DESC LIMIT ?1)",
                [KEEP_PICTURES],
            )
        });
    }
}

impl Cache {
    /// A sticker made earlier from the same picture: its key, encrypted for the
    /// account itself, and how many seconds ago that was.
    pub fn made(&self, hash: &str) -> Option<(String, i64)> {
        self.with(|db| {
            db.query_row("SELECT body, made_at FROM made WHERE hash = ?1", [hash], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()
        })
        .flatten()
        .map(|(body, at): (String, i64)| (body, now() - at))
    }

    pub fn keep_made(&self, hash: &str, body: &str) {
        self.with(|db| {
            db.execute(
                "INSERT OR REPLACE INTO made (hash, body, made_at) VALUES (?1, ?2, ?3)",
                params![hash, body, now()],
            )
        });
    }

    /// Stickers as the server has them: encrypted.
    pub fn sticker(&self, id: &str) -> Option<String> {
        self.with(|db| db.query_row("SELECT data FROM stickers WHERE id = ?1", [id], |r| r.get(0)).optional()).flatten()
    }

    pub fn keep_sticker(&self, id: &str, data: &str) {
        self.with(|db| {
            db.execute("INSERT OR REPLACE INTO stickers (id, data) VALUES (?1, ?2)", params![id, data])?;
            db.execute(
                "DELETE FROM stickers WHERE n NOT IN (SELECT n FROM stickers ORDER BY n DESC LIMIT ?1)",
                [KEEP_STICKERS],
            )
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_newest_pages() -> rusqlite::Result<()> {
        let cache = Cache::open(Path::new(":memory:"))?;
        for n in 0..KEEP + 10 {
            cache.put(&format!("k{n}"), "1");
        }
        assert!(cache.get("k0").is_none());
        assert_eq!(cache.get(&format!("k{}", KEEP + 9)).map(|p| p.0).as_deref(), Some("1"));
        for id in 0..KEEP_PICTURES + 5 {
            cache.keep_picture(id, "face");
        }
        assert_eq!((cache.picture(4), cache.picture(5).as_deref()), (None, Some("face")));
        for n in 0..KEEP_STICKERS + 5 {
            cache.keep_sticker(&format!("s{n}"), "locked");
        }
        assert_eq!((cache.sticker("s4"), cache.sticker("s5").as_deref()), (None, Some("locked")));
        cache.clear();
        assert!(cache.picture(5).is_none() && cache.sticker("s5").is_none());
        assert!(cache.get(&format!("k{}", KEEP + 9)).is_none());
        Ok(())
    }
}
