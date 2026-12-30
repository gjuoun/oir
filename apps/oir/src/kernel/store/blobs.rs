use std::fmt::Write as _;

use rusqlite::{OptionalExtension, params};
use sha2::{Digest, Sha256};

use super::Store;
use super::StoreError;

impl Store {
    /// Stores data deduplicated by SHA-256; returns its lowercase hex hash.
    pub fn put_blob(&mut self, data: &[u8]) -> Result<String, StoreError> {
        let hash = blob_hash(data);
        let size = i64::try_from(data.len()).unwrap_or(i64::MAX);
        let state = self.lock_state();
        state.conn.execute(
            "INSERT OR IGNORE INTO blobs(hash, size, data) VALUES (?1, ?2, ?3)",
            params![hash, size, data],
        )?;
        Ok(hash)
    }

    /// Fetches a blob by its SHA-256 hex hash.
    pub fn get_blob(&self, hash: &str) -> Result<Option<Vec<u8>>, StoreError> {
        let state = self.lock_state();
        let data: Option<Vec<u8>> = state
            .conn
            .query_row(
                "SELECT data FROM blobs WHERE hash = ?1",
                params![hash],
                |row| row.get(0),
            )
            .optional()?;
        Ok(data)
    }
}

/// Lowercase hex SHA-256 of data.
fn blob_hash(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let mut out = String::with_capacity(64);
    for byte in digest {
        let _ = write!(out, "{byte:02x}");
    }
    out
}
