//! SQLite (`rusqlite`, bundled) persistence and versioned migrations.
//!
//! Stores conversations and messages in `dirs::data_dir()/Anu/anu.db` using WAL
//! mode, `PRAGMA user_version` ordered migrations, foreign keys with
//! `ON DELETE CASCADE`, and an index on `(conversation_id, created_at)`.

pub mod history;

use crate::providers::Role;
use directories::BaseDirs;
use rusqlite::{Connection, ErrorCode, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use thiserror::Error;

pub const CURRENT_SCHEMA_VERSION: i32 = 2;

const MIGRATIONS: &[(i32, &str)] = &[
    (
        1,
        "CREATE TABLE IF NOT EXISTS conversations (
             id TEXT PRIMARY KEY,
             title TEXT NOT NULL,
             created_at INTEGER NOT NULL,
             updated_at INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS messages (
             id TEXT PRIMARY KEY,
             conversation_id TEXT NOT NULL,
             role TEXT NOT NULL CHECK (role IN ('system', 'user', 'assistant')),
             content TEXT NOT NULL,
             provider TEXT,
             model_id TEXT,
             status TEXT NOT NULL CHECK (status IN ('complete', 'cancelled', 'error')),
             created_at INTEGER NOT NULL,
             FOREIGN KEY (conversation_id) REFERENCES conversations(id) ON DELETE CASCADE
         );
         CREATE INDEX IF NOT EXISTS idx_messages_conversation_created
             ON messages(conversation_id, created_at);",
    ),
    (
        2,
        "ALTER TABLE messages ADD COLUMN via_fallback INTEGER NOT NULL DEFAULT 0;",
    ),
];

static ID_COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MessageStatus {
    Complete,
    Cancelled,
    Error,
}

impl MessageStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            MessageStatus::Complete => "complete",
            MessageStatus::Cancelled => "cancelled",
            MessageStatus::Error => "error",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, StoreError> {
        match raw {
            "complete" => Ok(MessageStatus::Complete),
            "cancelled" => Ok(MessageStatus::Cancelled),
            "error" => Ok(MessageStatus::Error),
            other => Err(StoreError::InvalidData(format!(
                "unknown message status: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conversation {
    pub id: String,
    pub title: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredMessage {
    pub id: String,
    pub conversation_id: String,
    pub role: Role,
    pub content: String,
    pub provider: Option<String>,
    pub model_id: Option<String>,
    pub via_fallback: bool,
    pub status: MessageStatus,
    pub created_at: i64,
}

#[derive(Debug, Clone)]
pub struct NewMessage {
    pub conversation_id: String,
    pub role: Role,
    pub content: String,
    pub provider: Option<String>,
    pub model_id: Option<String>,
    pub via_fallback: bool,
    pub status: MessageStatus,
}

#[derive(Debug, Clone)]
pub struct MessageUpdate {
    pub content: String,
    pub provider: Option<String>,
    pub model_id: Option<String>,
    pub via_fallback: bool,
    pub status: MessageStatus,
}

#[derive(Debug, Error)]
pub enum StoreError {
    #[error(
        "Database schema version {found} is newer than supported version {supported}; refusing to open to prevent data corruption."
    )]
    NewerSchema { found: i32, supported: i32 },
    #[error("Database is locked by another process. Close other instances of Anu and try again.")]
    Locked,
    #[error("Database file is corrupt or not a valid SQLite database: {0}")]
    Corrupt(String),
    #[error("Could not determine OS data directory for Anu.")]
    NoDataDir,
    #[error("Storage IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Invalid stored data: {0}")]
    InvalidData(String),
    #[error("Database error: {0}")]
    Database(String),
}

impl From<rusqlite::Error> for StoreError {
    fn from(err: rusqlite::Error) -> Self {
        match &err {
            rusqlite::Error::SqliteFailure(ffi, _) => match ffi.code {
                ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked => StoreError::Locked,
                ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt => {
                    StoreError::Corrupt(err.to_string())
                }
                _ => StoreError::Database(err.to_string()),
            },
            _ => StoreError::Database(err.to_string()),
        }
    }
}

/// Returns `dirs::data_dir()/Anu/anu.db`.
pub fn db_file_path() -> Option<PathBuf> {
    BaseDirs::new().map(|dirs| dirs.data_dir().join("Anu").join("anu.db"))
}

/// Derives a conversation title from the first non-empty line of the first user
/// message, trimmed to roughly 40 characters without calling any LLM.
pub fn auto_title(first_user_message: &str) -> String {
    const MAX_CHARS: usize = 40;
    let first_line = first_user_message
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");

    if first_line.is_empty() {
        return String::from("New chat");
    }

    let count = first_line.chars().count();
    if count <= MAX_CHARS {
        first_line.to_owned()
    } else {
        let mut truncated: String = first_line.chars().take(MAX_CHARS - 1).collect();
        if let Some(last_space) = truncated.rfind(' ') {
            if last_space >= 20 {
                truncated.truncate(last_space);
            }
        }
        truncated = truncated.trim_end().to_owned();
        truncated.push('…');
        truncated
    }
}

pub struct Store {
    conn: Connection,
}

impl Store {
    pub fn open_default() -> Result<Self, StoreError> {
        let path = db_file_path().ok_or(StoreError::NoDataDir)?;
        Self::open(&path)
    }

    pub fn open(path: &Path) -> Result<Self, StoreError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        Self::init_connection(conn, true)
    }

    pub fn open_in_memory() -> Result<Self, StoreError> {
        let conn = Connection::open_in_memory()?;
        Self::init_connection(conn, false)
    }

    fn init_connection(mut conn: Connection, enable_wal: bool) -> Result<Self, StoreError> {
        conn.busy_timeout(std::time::Duration::from_millis(5000))?;

        // Check schema version BEFORE issuing any write or switching journal mode,
        // so opening a newer database refuses cleanly without modifying the file.
        let version: i32 = conn.query_row("PRAGMA user_version;", [], |row| row.get(0))?;
        if version > CURRENT_SCHEMA_VERSION {
            return Err(StoreError::NewerSchema {
                found: version,
                supported: CURRENT_SCHEMA_VERSION,
            });
        }

        conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        if enable_wal {
            conn.query_row("PRAGMA journal_mode = WAL;", [], |row| {
                let _: String = row.get(0)?;
                Ok(())
            })?;
        }

        for &(target_version, sql) in MIGRATIONS {
            if version < target_version {
                let tx = conn.transaction()?;
                tx.execute_batch(sql)?;
                tx.pragma_update(None, "user_version", target_version)?;
                tx.commit()?;
            }
        }

        Ok(Self { conn })
    }

    pub fn schema_version(&self) -> Result<i32, StoreError> {
        let v: i32 = self
            .conn
            .query_row("PRAGMA user_version;", [], |row| row.get(0))?;
        Ok(v)
    }

    pub fn create_conversation(&self, title: &str) -> Result<Conversation, StoreError> {
        let id = next_id("conv");
        let now = now_millis();
        let clean_title = if title.trim().is_empty() {
            "New chat"
        } else {
            title.trim()
        };

        self.conn.execute(
            "INSERT INTO conversations (id, title, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![id, clean_title, now, now],
        )?;

        Ok(Conversation {
            id,
            title: clean_title.to_owned(),
            created_at: now,
            updated_at: now,
        })
    }

    pub fn list_conversations(&self) -> Result<Vec<Conversation>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, title, created_at, updated_at
             FROM conversations
             ORDER BY updated_at DESC, created_at DESC, rowid DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(Conversation {
                id: row.get(0)?,
                title: row.get(1)?,
                created_at: row.get(2)?,
                updated_at: row.get(3)?,
            })
        })?;

        let mut list = Vec::new();
        for row in rows {
            list.push(row?);
        }
        Ok(list)
    }

    pub fn get_conversation(&self, id: &str) -> Result<Option<Conversation>, StoreError> {
        self.conn
            .query_row(
                "SELECT id, title, created_at, updated_at
                 FROM conversations
                 WHERE id = ?1",
                params![id],
                |row| {
                    Ok(Conversation {
                        id: row.get(0)?,
                        title: row.get(1)?,
                        created_at: row.get(2)?,
                        updated_at: row.get(3)?,
                    })
                },
            )
            .optional()
            .map_err(StoreError::from)
    }

    pub fn rename_conversation(&self, id: &str, new_title: &str) -> Result<(), StoreError> {
        let title = new_title.trim();
        if title.is_empty() {
            return Err(StoreError::InvalidData(String::from(
                "Conversation title cannot be empty.",
            )));
        }
        let now = now_millis();
        self.conn.execute(
            "UPDATE conversations SET title = ?1, updated_at = ?2 WHERE id = ?3",
            params![title, now, id],
        )?;
        Ok(())
    }

    pub fn delete_conversation(&self, id: &str) -> Result<(), StoreError> {
        self.conn
            .execute("DELETE FROM conversations WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn append_message(&self, msg: &NewMessage) -> Result<StoredMessage, StoreError> {
        let id = next_id("msg");
        let now = now_millis();
        let role_str = role_to_str(msg.role);
        let status_str = msg.status.as_str();
        let via_fallback_int: i64 = i64::from(msg.via_fallback);

        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO messages
                 (id, conversation_id, role, content, provider, model_id, via_fallback, status, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                id,
                msg.conversation_id,
                role_str,
                msg.content,
                msg.provider,
                msg.model_id,
                via_fallback_int,
                status_str,
                now
            ],
        )?;
        tx.execute(
            "UPDATE conversations SET updated_at = ?1 WHERE id = ?2",
            params![now, msg.conversation_id],
        )?;
        tx.commit()?;

        Ok(StoredMessage {
            id,
            conversation_id: msg.conversation_id.clone(),
            role: msg.role,
            content: msg.content.clone(),
            provider: msg.provider.clone(),
            model_id: msg.model_id.clone(),
            via_fallback: msg.via_fallback,
            status: msg.status,
            created_at: now,
        })
    }

    pub fn update_message(&self, id: &str, update: &MessageUpdate) -> Result<(), StoreError> {
        let now = now_millis();
        let via_fallback_int: i64 = i64::from(update.via_fallback);
        let tx = self.conn.unchecked_transaction()?;
        let conversation_id: Option<String> = tx
            .query_row(
                "SELECT conversation_id FROM messages WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?;
        tx.execute(
            "UPDATE messages
             SET content = ?1, provider = ?2, model_id = ?3, via_fallback = ?4, status = ?5
             WHERE id = ?6",
            params![
                update.content,
                update.provider,
                update.model_id,
                via_fallback_int,
                update.status.as_str(),
                id
            ],
        )?;
        if let Some(conv_id) = conversation_id {
            tx.execute(
                "UPDATE conversations SET updated_at = ?1 WHERE id = ?2",
                params![now, conv_id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn load_messages(&self, conversation_id: &str) -> Result<Vec<StoredMessage>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, conversation_id, role, content, provider, model_id, via_fallback, status, created_at
             FROM messages
             WHERE conversation_id = ?1
             ORDER BY created_at ASC, rowid ASC",
        )?;

        let rows = stmt.query_map(params![conversation_id], |row| {
            let role_raw: String = row.get(2)?;
            let status_raw: String = row.get(7)?;
            let via_fallback_int: i64 = row.get(6)?;
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                role_raw,
                row.get::<_, String>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<String>>(5)?,
                via_fallback_int != 0,
                status_raw,
                row.get::<_, i64>(8)?,
            ))
        })?;

        let mut list = Vec::new();
        for row in rows {
            let (
                id,
                conversation_id,
                role_raw,
                content,
                provider,
                model_id,
                via_fallback,
                status_raw,
                created_at,
            ) = row?;
            list.push(StoredMessage {
                id,
                conversation_id,
                role: role_from_str(&role_raw)?,
                content,
                provider,
                model_id,
                via_fallback,
                status: MessageStatus::parse(&status_raw)?,
                created_at,
            });
        }
        Ok(list)
    }
}

fn role_to_str(role: Role) -> &'static str {
    match role {
        Role::System => "system",
        Role::User => "user",
        Role::Assistant => "assistant",
    }
}

fn role_from_str(raw: &str) -> Result<Role, StoreError> {
    match raw {
        "system" => Ok(Role::System),
        "user" => Ok(Role::User),
        "assistant" => Ok(Role::Assistant),
        other => Err(StoreError::InvalidData(format!("unknown role: {other}"))),
    }
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn next_id(prefix: &str) -> String {
    let seq = ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{prefix}_{nanos:x}_{seq:x}")
}

#[cfg(test)]
mod tests {
    use super::{
        CURRENT_SCHEMA_VERSION, MessageStatus, MessageUpdate, NewMessage, Store, StoreError,
        auto_title,
    };
    use crate::providers::Role;
    use rusqlite::Connection;
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_db_path(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        std::env::temp_dir()
            .join(format!("anu-store-test-{tag}-{}-{nanos}", std::process::id()))
            .join("anu.db")
    }

    fn cleanup(path: &std::path::Path) {
        if let Some(dir) = path.parent() {
            let _ = fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn migration_from_empty_database_sets_version_and_wal() {
        let path = temp_db_path("migrate");
        let store = Store::open(&path).expect("open store");
        assert_eq!(store.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);

        let mode: String = store
            .conn
            .query_row("PRAGMA journal_mode;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode.to_lowercase(), "wal");
        cleanup(&path);
    }

    #[test]
    fn refuses_newer_schema_version_without_modifying_file() {
        let path = temp_db_path("newer");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        {
            let conn = Connection::open(&path).unwrap();
            conn.pragma_update(None, "user_version", CURRENT_SCHEMA_VERSION + 5)
                .unwrap();
        }

        let err = match Store::open(&path) {
            Ok(_) => panic!("expected NewerSchema error"),
            Err(e) => e,
        };
        assert!(matches!(
            err,
            StoreError::NewerSchema { found, supported }
                if found == CURRENT_SCHEMA_VERSION + 5 && supported == CURRENT_SCHEMA_VERSION
        ));

        let check = Connection::open(&path).unwrap();
        let ver: i32 = check
            .query_row("PRAGMA user_version;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, CURRENT_SCHEMA_VERSION + 5);
        cleanup(&path);
    }

    #[test]
    fn corrupt_database_file_returns_error_without_panic() {
        let path = temp_db_path("corrupt");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"this is definitely not a sqlite database file!!!").unwrap();

        let err = match Store::open(&path) {
            Ok(_) => panic!("expected error for corrupt db"),
            Err(e) => e,
        };
        assert!(matches!(err, StoreError::Corrupt(_)));
        cleanup(&path);
    }

    #[test]
    fn crud_and_cascade_delete_and_partial_cancel() {
        let store = Store::open_in_memory().unwrap();

        let c1 = store.create_conversation("First chat").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(2));
        let c2 = store.create_conversation("Second chat").unwrap();

        let list = store.list_conversations().unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, c2.id); // newest first
        assert_eq!(list[1].id, c1.id);

        std::thread::sleep(std::time::Duration::from_millis(2));
        store.rename_conversation(&c1.id, "Renamed first").unwrap();
        let list = store.list_conversations().unwrap();
        assert_eq!(list[0].id, c1.id); // updated_at bumped on rename
        assert_eq!(list[0].title, "Renamed first");

        store
            .append_message(&NewMessage {
                conversation_id: c1.id.clone(),
                role: Role::User,
                content: String::from("Hello"),
                provider: None,
                model_id: None,
                via_fallback: false,
                status: MessageStatus::Complete,
            })
            .unwrap();

        let partial = store
            .append_message(&NewMessage {
                conversation_id: c1.id.clone(),
                role: Role::Assistant,
                content: String::from("Partial reply"),
                provider: Some(String::from("gemini")),
                model_id: Some(String::from("gemini-2.5-flash")),
                via_fallback: true,
                status: MessageStatus::Cancelled,
            })
            .unwrap();

        let msgs = store.load_messages(&c1.id).unwrap();
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].content, "Hello");
        assert_eq!(msgs[1].content, "Partial reply");
        assert_eq!(msgs[1].status, MessageStatus::Cancelled);
        assert!(msgs[1].via_fallback);
        assert_eq!(msgs[1].provider.as_deref(), Some("gemini"));

        store
            .update_message(
                &partial.id,
                &MessageUpdate {
                    content: String::from("Updated partial"),
                    provider: Some(String::from("gemini")),
                    model_id: Some(String::from("gemini-2.5-flash")),
                    via_fallback: true,
                    status: MessageStatus::Error,
                },
            )
            .unwrap();
        let msgs = store.load_messages(&c1.id).unwrap();
        assert_eq!(msgs[1].content, "Updated partial");
        assert_eq!(msgs[1].status, MessageStatus::Error);

        store.delete_conversation(&c1.id).unwrap();
        assert!(store.get_conversation(&c1.id).unwrap().is_none());
        assert!(store.load_messages(&c1.id).unwrap().is_empty());
    }

    #[test]
    fn auto_title_uses_first_non_empty_line_and_trims() {
        assert_eq!(auto_title("   \n  Short title\nSecond line"), "Short title");
        assert_eq!(auto_title("   \n\t  "), "New chat");
        let long = auto_title(
            "Explain how SQLite WAL mode handles concurrent readers and a single writer safely",
        );
        assert!(long.ends_with('…'));
        assert!(long.chars().count() <= 40);
    }
}
