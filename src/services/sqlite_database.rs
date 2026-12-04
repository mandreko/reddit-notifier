use anyhow::{Context, Error, Result};
use sqlx::sqlite::{SqlitePool, SqliteRow};
use sqlx::Row;
use std::collections::HashMap;

use async_trait::async_trait;

use crate::models::database::{EndpointKind, EndpointRow, NotifiedPostRow, SubscriptionRow};
use crate::services::database::DatabaseService;

/// Parse an `endpoints` table row into an `EndpointRow`
fn endpoint_from_row(row: &SqliteRow) -> Result<EndpointRow> {
    let kind_str: String = row.get("kind");
    let kind = kind_str
        .parse::<EndpointKind>()
        .map_err(Error::msg)?;

    Ok(EndpointRow {
        id: row.get("id"),
        kind,
        config_json: row.get("config_json"),
        active: row.get("active"),
        note: row.get("note"),
    })
}

/// Parse a `notified_posts` table row into a `NotifiedPostRow`
///
/// Timestamps are stored by SQLite as plain text (`YYYY-MM-DD HH:MM:SS`,
/// produced by `CURRENT_TIMESTAMP` / `datetime('now')`), so they are read
/// verbatim as strings — no parsing or reformatting needed.
fn post_from_row(row: &SqliteRow) -> NotifiedPostRow {
    NotifiedPostRow {
        id: row.get("id"),
        subreddit: row.get("subreddit"),
        post_id: row.get("post_id"),
        first_seen_at: row.get("first_seen_at"),
    }
}

/// Production implementation of DatabaseService backed by SQLite.
///
/// This implementation owns all SQL for the application and exposes it
/// through the DatabaseService trait interface, which enables testing
/// with the mock implementation.
pub struct SqliteDatabaseService {
    pool: SqlitePool,
}

impl SqliteDatabaseService {
    /// Create a new SqliteDatabaseService with the given connection pool
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl DatabaseService for SqliteDatabaseService {
    // ========================================================================
    // Subscription Operations
    // ========================================================================

    async fn list_subscriptions(&self) -> Result<Vec<SubscriptionRow>> {
        let rows = sqlx::query(
            "SELECT id, subreddit, created_at FROM subscriptions ORDER BY subreddit ASC",
        )
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .iter()
            .map(|row| SubscriptionRow {
                id: row.get("id"),
                subreddit: row.get("subreddit"),
                created_at: row.get("created_at"),
            })
            .collect())
    }

    async fn create_subscription(&self, subreddit: &str) -> Result<i64> {
        let result = sqlx::query("INSERT INTO subscriptions (subreddit) VALUES (?)")
            .bind(subreddit)
            .execute(&self.pool)
            .await?;

        Ok(result.last_insert_rowid())
    }

    async fn delete_subscription(&self, id: i64) -> Result<()> {
        sqlx::query("DELETE FROM subscriptions WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn get_subscription_endpoints(&self, subscription_id: i64) -> Result<Vec<EndpointRow>> {
        let rows = sqlx::query(
            "SELECT e.id, e.kind, e.config_json, e.active, e.note
             FROM endpoints e
             JOIN subscription_endpoints se ON e.id = se.endpoint_id
             WHERE se.subscription_id = ?
             ORDER BY e.id ASC",
        )
        .bind(subscription_id)
        .fetch_all(&self.pool)
        .await?;

        rows.iter().map(endpoint_from_row).collect()
    }

    // ========================================================================
    // Endpoint Operations
    // ========================================================================

    async fn list_endpoints(&self) -> Result<Vec<EndpointRow>> {
        let rows =
            sqlx::query("SELECT id, kind, config_json, active, note FROM endpoints ORDER BY id ASC")
                .fetch_all(&self.pool)
                .await?;

        rows.iter().map(endpoint_from_row).collect()
    }

    async fn create_endpoint(
        &self,
        kind: &str,
        config_json: &str,
        note: Option<&str>,
    ) -> Result<i64> {
        let result = sqlx::query(
            "INSERT INTO endpoints (kind, config_json, active, note) VALUES (?, ?, 1, ?)",
        )
        .bind(kind)
        .bind(config_json)
        .bind(note)
        .execute(&self.pool)
        .await?;

        Ok(result.last_insert_rowid())
    }

    async fn update_endpoint(
        &self,
        id: i64,
        config_json: &str,
        note: Option<&str>,
    ) -> Result<()> {
        sqlx::query("UPDATE endpoints SET config_json = ?, note = ? WHERE id = ?")
            .bind(config_json)
            .bind(note)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn delete_endpoint(&self, id: i64) -> Result<()> {
        sqlx::query("DELETE FROM endpoints WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn toggle_endpoint_active(&self, id: i64) -> Result<bool> {
        sqlx::query("UPDATE endpoints SET active = NOT active WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;

        let row = sqlx::query("SELECT active FROM endpoints WHERE id = ?")
            .bind(id)
            .fetch_one(&self.pool)
            .await?;

        Ok(row.get("active"))
    }

    // ========================================================================
    // Junction Table Operations
    // ========================================================================

    async fn link_subscription_endpoint(
        &self,
        subscription_id: i64,
        endpoint_id: i64,
    ) -> Result<()> {
        sqlx::query(
            "INSERT OR IGNORE INTO subscription_endpoints (subscription_id, endpoint_id) VALUES (?, ?)",
        )
        .bind(subscription_id)
        .bind(endpoint_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn unlink_subscription_endpoint(
        &self,
        subscription_id: i64,
        endpoint_id: i64,
    ) -> Result<()> {
        sqlx::query("DELETE FROM subscription_endpoints WHERE subscription_id = ? AND endpoint_id = ?")
            .bind(subscription_id)
            .bind(endpoint_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    // ========================================================================
    // Notified Posts Operations
    // ========================================================================

    async fn list_notified_posts(&self, limit: i64, offset: i64) -> Result<Vec<NotifiedPostRow>> {
        let rows = sqlx::query(
            "SELECT id, subreddit, post_id, first_seen_at FROM notified_posts ORDER BY first_seen_at DESC LIMIT ? OFFSET ?",
        )
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;

        Ok(rows.iter().map(post_from_row).collect())
    }

    async fn list_notified_posts_by_subreddit(
        &self,
        subreddit: &str,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<NotifiedPostRow>> {
        let rows = sqlx::query(
            "SELECT id, subreddit, post_id, first_seen_at FROM notified_posts
             WHERE subreddit = ?
             ORDER BY first_seen_at DESC
             LIMIT ? OFFSET ?",
        )
        .bind(subreddit)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;

        Ok(rows.iter().map(post_from_row).collect())
    }

    async fn delete_notified_post(&self, id: i64) -> Result<()> {
        sqlx::query("DELETE FROM notified_posts WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn cleanup_old_posts(&self, days_to_keep: i64) -> Result<u64> {
        // Let SQLite compute the cutoff so the comparison stays in the same
        // text format used by datetime('now')-generated timestamps.
        let modifier = format!("-{} days", days_to_keep);
        let result = sqlx::query("DELETE FROM notified_posts WHERE first_seen_at < datetime('now', ?)")
            .bind(modifier)
            .execute(&self.pool)
            .await?;

        Ok(result.rows_affected())
    }

    // ========================================================================
    // Poller-Specific Operations
    // ========================================================================

    async fn unique_subreddits(&self) -> Result<Vec<String>> {
        let rows = sqlx::query(
            "SELECT DISTINCT s.subreddit
             FROM subscriptions s
             JOIN subscription_endpoints se ON s.id = se.subscription_id
             JOIN endpoints e ON se.endpoint_id = e.id
             WHERE e.active = 1
             ORDER BY s.subreddit ASC",
        )
        .fetch_all(&self.pool)
        .await?;

        Ok(rows.iter().map(|row| row.get("subreddit")).collect())
    }

    async fn all_subreddit_endpoint_mappings(
        &self,
    ) -> Result<HashMap<String, Vec<EndpointRow>>> {
        let rows = sqlx::query(
            "SELECT s.subreddit, e.id, e.kind, e.config_json, e.active, e.note
             FROM subscriptions s
             JOIN subscription_endpoints se ON s.id = se.subscription_id
             JOIN endpoints e ON se.endpoint_id = e.id
             WHERE e.active = 1
             ORDER BY s.subreddit ASC, e.id ASC",
        )
        .fetch_all(&self.pool)
        .await?;

        let mut mappings: HashMap<String, Vec<EndpointRow>> = HashMap::new();
        for row in &rows {
            let subreddit: String = row.get("subreddit");
            mappings
                .entry(subreddit)
                .or_default()
                .push(endpoint_from_row(row)?);
        }

        Ok(mappings)
    }

    async fn record_if_new(&self, subreddit: &str, post_id: &str) -> Result<bool> {
        let result = sqlx::query(
            "INSERT INTO notified_posts (subreddit, post_id, first_seen_at) VALUES (?, ?, datetime('now'))",
        )
        .bind(subreddit)
        .bind(post_id)
        .execute(&self.pool)
        .await;

        match result {
            Ok(_) => Ok(true),
            Err(e) => {
                // Check if this is a UNIQUE constraint violation (post already exists)
                if e.to_string().contains("UNIQUE constraint failed") {
                    Ok(false)
                } else {
                    Err(e).context("Failed to record post")
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Create a service backed by a fresh in-memory database with migrations applied.
    ///
    /// Uses a single pooled connection so all queries share one in-memory database.
    async fn setup_db() -> SqliteDatabaseService {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .acquire_timeout(std::time::Duration::from_secs(5))
            .connect("sqlite::memory:")
            .await
            .expect("Failed to create in-memory database");
        sqlx::migrate!()
            .run(&pool)
            .await
            .expect("Failed to run migrations");
        SqliteDatabaseService::new(pool)
    }

    #[tokio::test]
    async fn test_record_if_new() {
        let db = setup_db().await;

        // First insert should return true
        let result = db.record_if_new("rust", "abc123").await.unwrap();
        assert!(result);

        // Second insert with same post_id should return false
        let result = db.record_if_new("rust", "abc123").await.unwrap();
        assert!(!result);

        // Different post_id should return true
        let result = db.record_if_new("rust", "def456").await.unwrap();
        assert!(result);
    }

    #[tokio::test]
    async fn test_subscription_crud() {
        let db = setup_db().await;

        // Create
        let id = db.create_subscription("rust").await.unwrap();
        assert!(id > 0);

        // List
        let subs = db.list_subscriptions().await.unwrap();
        assert_eq!(subs.len(), 1);
        assert_eq!(subs[0].subreddit, "rust");

        // Delete
        db.delete_subscription(id).await.unwrap();
        let subs = db.list_subscriptions().await.unwrap();
        assert_eq!(subs.len(), 0);
    }

    #[tokio::test]
    async fn test_endpoint_crud() {
        let db = setup_db().await;

        // Create
        let config = r#"{"webhook_url":"https://example.com/webhook"}"#;
        let id = db
            .create_endpoint("discord", config, Some("Test endpoint"))
            .await
            .unwrap();
        assert!(id > 0);

        // List
        let endpoints = db.list_endpoints().await.unwrap();
        assert_eq!(endpoints.len(), 1);
        assert_eq!(endpoints[0].config_json, config);
        assert!(endpoints[0].active);

        // Update
        let new_config = r#"{"webhook_url":"https://example.com/webhook2"}"#;
        db.update_endpoint(id, new_config, Some("Updated"))
            .await
            .unwrap();

        let endpoints = db.list_endpoints().await.unwrap();
        assert_eq!(endpoints[0].config_json, new_config);
        assert_eq!(endpoints[0].note, Some("Updated".to_string()));

        // Toggle active
        let is_active = db.toggle_endpoint_active(id).await.unwrap();
        assert!(!is_active);

        let is_active = db.toggle_endpoint_active(id).await.unwrap();
        assert!(is_active);

        // Delete
        db.delete_endpoint(id).await.unwrap();
        let endpoints = db.list_endpoints().await.unwrap();
        assert_eq!(endpoints.len(), 0);
    }

    #[tokio::test]
    async fn test_link_unlink() {
        let db = setup_db().await;

        // Create subscription and endpoint
        let sub_id = db.create_subscription("rust").await.unwrap();
        let config = r#"{"webhook_url":"https://example.com/webhook"}"#;
        let end_id = db.create_endpoint("discord", config, None).await.unwrap();

        // Link
        db.link_subscription_endpoint(sub_id, end_id).await.unwrap();

        // Verify link
        let endpoints = db.get_subscription_endpoints(sub_id).await.unwrap();
        assert_eq!(endpoints.len(), 1);
        assert_eq!(endpoints[0].id, end_id);

        // Unlink
        db.unlink_subscription_endpoint(sub_id, end_id).await.unwrap();

        let endpoints = db.get_subscription_endpoints(sub_id).await.unwrap();
        assert_eq!(endpoints.len(), 0);
    }

    #[tokio::test]
    async fn test_unique_subreddits() {
        let db = setup_db().await;

        // Create two subscriptions with the same subreddit name
        let sub1_id = db.create_subscription("rust").await.unwrap();
        let _sub2_id = db.create_subscription("programming").await.unwrap();

        // Create endpoint and link to both subscriptions
        let config = r#"{"webhook_url":"https://example.com/webhook"}"#;
        let end_id = db.create_endpoint("discord", config, None).await.unwrap();

        db.link_subscription_endpoint(sub1_id, end_id).await.unwrap();

        // Verify unique subreddits
        let subreddits = db.unique_subreddits().await.unwrap();
        assert_eq!(subreddits.len(), 1);
        assert_eq!(subreddits[0], "rust");
    }

    #[tokio::test]
    async fn test_list_notified_posts() {
        let db = setup_db().await;

        // Record some posts
        db.record_if_new("rust", "post1").await.unwrap();
        db.record_if_new("rust", "post2").await.unwrap();
        db.record_if_new("programming", "post3").await.unwrap();

        // List all
        let posts = db.list_notified_posts(10, 0).await.unwrap();
        assert_eq!(posts.len(), 3);

        // List by subreddit (also verifies subreddit/post_id aren't swapped in the DB)
        let rust_posts = db.list_notified_posts_by_subreddit("rust", 10, 0).await.unwrap();
        assert_eq!(rust_posts.len(), 2);
        assert!(rust_posts.iter().all(|p| p.subreddit == "rust"));

        let prog_posts = db
            .list_notified_posts_by_subreddit("programming", 10, 0)
            .await
            .unwrap();
        assert_eq!(prog_posts.len(), 1);
    }

    #[tokio::test]
    async fn test_delete_subscription() {
        let db = setup_db().await;

        // Create subscription with endpoint link
        let sub_id = db.create_subscription("rust").await.unwrap();
        let config = r#"{"webhook_url":"https://example.com/webhook"}"#;
        let end_id = db.create_endpoint("discord", config, None).await.unwrap();
        db.link_subscription_endpoint(sub_id, end_id).await.unwrap();

        // Delete subscription
        db.delete_subscription(sub_id).await.unwrap();

        // Verify subscription is gone
        let subs = db.list_subscriptions().await.unwrap();
        assert_eq!(subs.len(), 0);

        // Verify endpoint still exists
        let endpoints = db.list_endpoints().await.unwrap();
        assert_eq!(endpoints.len(), 1);
    }
}