//! SQLite image blob cache (TTL + bounded LRU byte cap) and permanent resolved Store CDN URL cache.

use rusqlite::{OptionalExtension, TransactionBehavior, params};

use super::{DbError, PulseDb};

impl PulseDb {
    pub(crate) fn forget_image(&self, key: &str) -> Result<(), DbError> {
        self.conn
            .execute("DELETE FROM image_cache WHERE key=?1", params![key])?;
        Ok(())
    }

    /// Looks up a cached image blob if it exists and is within `ttl_secs` of `now_utc`.
    ///
    /// - Returns `Ok(None)` without deleting the row on miss, expiry, non-positive TTL,
    ///   or backward clock skew (`now_utc < fetched_at_utc`).
    /// - Refreshes `last_accessed_utc` on hit so LRU eviction tracks recency accurately.
    pub fn get_cached_image(
        &self,
        key: &str,
        now_utc: i64,
        ttl_secs: i64,
    ) -> Result<Option<Vec<u8>>, DbError> {
        if key.trim().is_empty() || ttl_secs <= 0 {
            return Ok(None);
        }

        let row: Option<(Vec<u8>, i64)> = self
            .conn
            .query_row(
                "SELECT bytes, fetched_at_utc FROM image_cache WHERE key = ?1",
                params![key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;

        let Some((bytes, fetched_at_utc)) = row else {
            return Ok(None);
        };

        // Guard backward clock skew safely in i128 without overflow or forever-pinned entries.
        if now_utc < fetched_at_utc {
            return Ok(None);
        }
        let age_secs = (i128::from(now_utc) - i128::from(fetched_at_utc)) as u128;
        if age_secs > ttl_secs as u128 {
            return Ok(None);
        }

        self.conn.execute(
            "UPDATE image_cache SET last_accessed_utc = ?1 WHERE key = ?2",
            params![now_utc, key],
        )?;

        Ok(Some(bytes))
    }

    /// Inserts or replaces an image blob in `image_cache`, enforcing `self.image_cache_max_bytes`
    /// via deterministic LRU eviction (`last_accessed_utc ASC, key ASC`).
    ///
    /// If `bytes.len() as u64 > self.image_cache_max_bytes`, any stale entry for `key` is removed
    /// and the oversized blob is skipped without evicting unrelated cached entries.
    pub fn put_cached_image(
        &mut self,
        key: &str,
        bytes: &[u8],
        content_type: &str,
        now_utc: i64,
    ) -> Result<(), DbError> {
        if key.trim().is_empty() {
            return Err(DbError::InvalidInput(
                "image cache key must not be empty".to_owned(),
            ));
        }

        let size_bytes_u64 = bytes.len() as u64;
        let size_bytes_i64 = i64::try_from(bytes.len()).map_err(|_| {
            DbError::InvalidInput("image payload exceeds i64::MAX bytes".to_owned())
        })?;

        if size_bytes_u64 > self.image_cache_max_bytes {
            // Remove any stale bytes previously stored under `key` without touching other entries.
            self.conn
                .execute("DELETE FROM image_cache WHERE key = ?1", params![key])?;
            return Ok(());
        }

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;

        // Upsert first so replacing an existing key reflects its updated size before eviction.
        tx.execute(
            "INSERT INTO image_cache (key, bytes, content_type, size_bytes, fetched_at_utc, last_accessed_utc)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5)
             ON CONFLICT(key) DO UPDATE SET
                 bytes = excluded.bytes,
                 content_type = excluded.content_type,
                 size_bytes = excluded.size_bytes,
                 fetched_at_utc = excluded.fetched_at_utc,
                 last_accessed_utc = excluded.last_accessed_utc",
            params![key, bytes, content_type, size_bytes_i64, now_utc],
        )?;

        let total_i64: i64 = tx.query_row(
            "SELECT COALESCE(SUM(size_bytes), 0) FROM image_cache",
            [],
            |r| r.get(0),
        )?;
        let mut total = total_i64.max(0) as u64;

        if total > self.image_cache_max_bytes {
            let victims = {
                let mut stmt = tx.prepare(
                    "SELECT key, size_bytes
                     FROM image_cache
                     WHERE key != ?1
                     ORDER BY last_accessed_utc ASC, key ASC",
                )?;
                let mut rows = stmt.query(params![key])?;
                let mut to_evict = Vec::new();
                while total > self.image_cache_max_bytes {
                    let Some(row) = rows.next()? else {
                        break;
                    };
                    let victim_key: String = row.get(0)?;
                    let victim_size: i64 = row.get(1)?;
                    to_evict.push(victim_key);
                    total = total.saturating_sub(victim_size.max(0) as u64);
                }
                to_evict
            };

            for victim_key in victims {
                tx.execute(
                    "DELETE FROM image_cache WHERE key = ?1",
                    params![victim_key],
                )?;
            }
        }

        tx.commit()?;
        Ok(())
    }

    /// Returns total cached payload bytes across all rows in `image_cache`.
    pub fn image_cache_total_bytes(&self) -> Result<u64, DbError> {
        let total: i64 = self.conn.query_row(
            "SELECT COALESCE(SUM(size_bytes), 0) FROM image_cache",
            [],
            |r| r.get(0),
        )?;
        Ok(total.max(0) as u64)
    }

    /// Returns the number of cached image rows in `image_cache`.
    pub fn image_cache_entry_count(&self) -> Result<u64, DbError> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM image_cache", [], |r| r.get(0))?;
        Ok(count.max(0) as u64)
    }

    /// Looks up a permanently cached Steam Store resolved artwork URL for `app_id`.
    pub fn get_resolved_asset_url(&self, app_id: u32) -> Result<Option<String>, DbError> {
        if app_id == 0 {
            return Ok(None);
        }
        let url: Option<String> = self
            .conn
            .query_row(
                "SELECT url FROM resolved_asset_urls WHERE app_id = ?1",
                params![app_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(url)
    }

    /// Permanently caches a resolved Steam Store artwork URL for `app_id`.
    pub fn put_resolved_asset_url(
        &mut self,
        app_id: u32,
        url: &str,
        now_utc: i64,
    ) -> Result<(), DbError> {
        if app_id == 0 {
            return Err(DbError::InvalidInput(
                "app_id must be greater than 0".to_owned(),
            ));
        }
        let trimmed = url.trim();
        if trimmed.is_empty() {
            return Err(DbError::InvalidInput(
                "resolved asset URL must not be empty".to_owned(),
            ));
        }

        self.conn.execute(
            "INSERT INTO resolved_asset_urls (app_id, url, resolved_at_utc)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(app_id) DO UPDATE SET
                 url = excluded.url,
                 resolved_at_utc = excluded.resolved_at_utc",
            params![app_id, trimmed, now_utc],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_cache_ttl_boundaries() {
        let mut db = PulseDb::open_in_memory().unwrap();
        let payload = b"cover-art-bytes".to_vec();
        db.put_cached_image("k1", &payload, "image/jpeg", 1_000)
            .unwrap();

        assert_eq!(db.get_cached_image("missing", 1_000, 60).unwrap(), None);
        assert_eq!(
            db.get_cached_image("k1", 1_000, 60).unwrap(),
            Some(payload.clone())
        );
        // Exact inclusive boundary: age == ttl.
        assert_eq!(
            db.get_cached_image("k1", 1_060, 60).unwrap(),
            Some(payload.clone())
        );
        // Expired by 1 second.
        assert_eq!(db.get_cached_image("k1", 1_061, 60).unwrap(), None);
        // Non-positive TTL always misses.
        assert_eq!(db.get_cached_image("k1", 1_000, 0).unwrap(), None);
        assert_eq!(db.get_cached_image("k1", 1_000, -10).unwrap(), None);
        // Non-destructive miss: relaxed TTL still reads retained bytes.
        assert_eq!(
            db.get_cached_image("k1", 1_061, 120).unwrap(),
            Some(payload)
        );
    }

    #[test]
    fn image_cache_clock_skew_returns_miss() {
        let mut db = PulseDb::open_in_memory().unwrap();
        db.put_cached_image("k1", b"abc", "image/png", 5_000)
            .unwrap();

        assert_eq!(db.get_cached_image("k1", 4_999, 3_600).unwrap(), None);
        assert_eq!(db.get_cached_image("k1", i64::MIN, 3_600).unwrap(), None);
    }

    #[test]
    fn image_cache_lru_eviction_updates_last_accessed() {
        let mut db = PulseDb::open_in_memory()
            .unwrap()
            .with_image_cache_max_bytes(100);
        let a = vec![1_u8; 40];
        let b = vec![2_u8; 40];
        let c = vec![3_u8; 40];

        db.put_cached_image("a", &a, "image/png", 10).unwrap();
        db.put_cached_image("b", &b, "image/png", 20).unwrap();
        assert_eq!(db.image_cache_total_bytes().unwrap(), 80);

        // Touch "a" at t=30 so "b" (t=20) becomes the least-recently-used entry.
        assert_eq!(
            db.get_cached_image("a", 30, 1_000).unwrap(),
            Some(a.clone())
        );

        db.put_cached_image("c", &c, "image/png", 40).unwrap();

        assert_eq!(db.get_cached_image("b", 40, 1_000).unwrap(), None);
        assert_eq!(db.get_cached_image("a", 40, 1_000).unwrap(), Some(a));
        assert_eq!(db.get_cached_image("c", 40, 1_000).unwrap(), Some(c));
        assert_eq!(db.image_cache_total_bytes().unwrap(), 80);
        assert_eq!(db.image_cache_entry_count().unwrap(), 2);
    }

    #[test]
    fn image_cache_lru_tie_break_deterministic() {
        let mut db = PulseDb::open_in_memory()
            .unwrap()
            .with_image_cache_max_bytes(60);
        let b = vec![2_u8; 30];
        let a = vec![1_u8; 30];
        let c = vec![3_u8; 30];

        db.put_cached_image("b", &b, "image/png", 10).unwrap();
        db.put_cached_image("a", &a, "image/png", 10).unwrap();
        db.put_cached_image("c", &c, "image/png", 10).unwrap();

        // Identical last_accessed_utc tie breaks on key ASC -> "a" evicted first.
        assert_eq!(db.get_cached_image("a", 10, 1_000).unwrap(), None);
        assert_eq!(db.get_cached_image("b", 10, 1_000).unwrap(), Some(b));
        assert_eq!(db.get_cached_image("c", 10, 1_000).unwrap(), Some(c));
        assert_eq!(db.image_cache_total_bytes().unwrap(), 60);
    }

    #[test]
    fn image_cache_overwrite_existing_key_without_spurious_eviction() {
        let mut db = PulseDb::open_in_memory()
            .unwrap()
            .with_image_cache_max_bytes(100);
        let a1 = vec![1_u8; 50];
        let b = vec![2_u8; 50];
        let a2 = vec![9_u8; 50];

        db.put_cached_image("a", &a1, "image/png", 10).unwrap();
        db.put_cached_image("b", &b, "image/png", 20).unwrap();
        db.put_cached_image("a", &a2, "image/png", 30).unwrap();

        assert_eq!(db.get_cached_image("a", 30, 1_000).unwrap(), Some(a2));
        assert_eq!(db.get_cached_image("b", 30, 1_000).unwrap(), Some(b));
        assert_eq!(db.image_cache_total_bytes().unwrap(), 100);
    }

    #[test]
    fn image_cache_oversized_blob_skipped_and_clears_stale_key() {
        let mut db = PulseDb::open_in_memory()
            .unwrap()
            .with_image_cache_max_bytes(50);
        let a = vec![1_u8; 30];
        let b = vec![2_u8; 20];
        let huge = vec![9_u8; 80];

        db.put_cached_image("a", &a, "image/png", 10).unwrap();
        db.put_cached_image("b", &b, "image/png", 20).unwrap();

        // Oversized overwrite of "a" removes stale "a" without evicting "b".
        db.put_cached_image("a", &huge, "image/png", 30).unwrap();
        assert_eq!(db.get_cached_image("a", 30, 1_000).unwrap(), None);
        assert_eq!(
            db.get_cached_image("b", 30, 1_000).unwrap(),
            Some(b.clone())
        );
        assert_eq!(db.image_cache_total_bytes().unwrap(), 20);

        // Oversized new key does not touch existing valid entries.
        db.put_cached_image("huge", &huge, "image/png", 40).unwrap();
        assert_eq!(db.get_cached_image("huge", 40, 1_000).unwrap(), None);
        assert_eq!(db.get_cached_image("b", 40, 1_000).unwrap(), Some(b));
        assert_eq!(db.image_cache_total_bytes().unwrap(), 20);

        // Zero-byte cap accepts put without error and stores 0 bytes.
        let mut zero_cap_db = PulseDb::open_in_memory()
            .unwrap()
            .with_image_cache_max_bytes(0);
        zero_cap_db
            .put_cached_image("x", &[1_u8; 10], "image/png", 50)
            .unwrap();
        assert_eq!(zero_cap_db.image_cache_total_bytes().unwrap(), 0);
        assert_eq!(zero_cap_db.image_cache_entry_count().unwrap(), 0);
    }

    #[test]
    fn image_cache_empty_key_rejected() {
        let mut db = PulseDb::open_in_memory().unwrap();
        assert!(matches!(
            db.put_cached_image("", b"x", "image/png", 100),
            Err(DbError::InvalidInput(_))
        ));
        assert!(matches!(
            db.put_cached_image("   ", b"x", "image/png", 100),
            Err(DbError::InvalidInput(_))
        ));
        assert_eq!(db.get_cached_image("", 100, 60).unwrap(), None);
    }

    #[test]
    fn resolved_asset_urls_roundtrip_upsert_and_validation() {
        let mut db = PulseDb::open_in_memory().unwrap();

        assert_eq!(db.get_resolved_asset_url(0).unwrap(), None);
        assert_eq!(db.get_resolved_asset_url(1_145_350).unwrap(), None);

        db.put_resolved_asset_url(
            1_145_350,
            "  https://shared.fastly.steamstatic.com/a/header.jpg  ",
            100,
        )
        .unwrap();
        assert_eq!(
            db.get_resolved_asset_url(1_145_350).unwrap().as_deref(),
            Some("https://shared.fastly.steamstatic.com/a/header.jpg")
        );

        // Upsert replaces URL cleanly.
        db.put_resolved_asset_url(
            1_145_350,
            "https://shared.fastly.steamstatic.com/b/header.jpg",
            200,
        )
        .unwrap();
        assert_eq!(
            db.get_resolved_asset_url(1_145_350).unwrap().as_deref(),
            Some("https://shared.fastly.steamstatic.com/b/header.jpg")
        );

        assert!(matches!(
            db.put_resolved_asset_url(0, "https://example.com/a.jpg", 100),
            Err(DbError::InvalidInput(_))
        ));
        assert!(matches!(
            db.put_resolved_asset_url(730, "   ", 100),
            Err(DbError::InvalidInput(_))
        ));
    }
}
