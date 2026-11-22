use std::{fs, time::Duration};

use anyhow::{Context, Result};
use chrono::Utc;
use serde_json::json;
use sqlx::{SqlitePool, sqlite::SqlitePoolOptions};

use crate::config::Config;

pub async fn connect(config: &Config) -> Result<SqlitePool> {
    fs::create_dir_all(&config.data_dir).context("creating data directory")?;
    let pool = SqlitePoolOptions::new()
        .max_connections(8)
        .acquire_timeout(Duration::from_secs(10))
        .after_connect(|connection, _| {
            Box::pin(async move {
                sqlx::query("PRAGMA foreign_keys = ON")
                    .execute(&mut *connection)
                    .await?;
                sqlx::query("PRAGMA journal_mode = WAL")
                    .execute(&mut *connection)
                    .await?;
                sqlx::query("PRAGMA busy_timeout = 5000")
                    .execute(&mut *connection)
                    .await?;
                Ok(())
            })
        })
        .connect(&config.database_url)
        .await
        .context("connecting to SQLite")?;
    sqlx::migrate!()
        .run(&pool)
        .await
        .context("applying database migrations")?;
    seed_settings(&pool, config).await?;
    Ok(pool)
}

async fn seed_settings(pool: &SqlitePool, config: &Config) -> Result<()> {
    let now = Utc::now().to_rfc3339();
    let values = [
        ("public_url", json!(config.public_url)),
        ("host_address", json!(config.host_address)),
        (
            "port_range",
            json!({"start": config.port_start, "end": config.port_end}),
        ),
        ("retention_default", json!(5)),
    ];
    for (key, value) in values {
        sqlx::query(
            "INSERT INTO settings(key, value_json, updated_at) VALUES (?, ?, ?) ON CONFLICT(key) DO NOTHING",
        )
        .bind(key)
        .bind(value.to_string())
        .bind(&now)
        .execute(pool)
        .await?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub async fn audit(
    pool: &SqlitePool,
    actor_type: &str,
    actor_id: Option<&str>,
    action: &str,
    target_type: &str,
    target_id: Option<&str>,
    outcome: &str,
    detail: serde_json::Value,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO audit_events(actor_type, actor_id, action, target_type, target_id, outcome, detail_json, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(actor_type)
    .bind(actor_id)
    .bind(action)
    .bind(target_type)
    .bind(target_id)
    .bind(outcome)
    .bind(detail.to_string())
    .bind(Utc::now().to_rfc3339())
    .execute(pool)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[tokio::test]
    async fn migration_enforces_exactly_one_owner() {
        let directory = tempdir().unwrap();
        let database = directory.path().join("owners.db");
        let url = format!("sqlite://{}?mode=rwc", database.display());
        let pool = SqlitePoolOptions::new().connect(&url).await.unwrap();
        sqlx::migrate!().run(&pool).await.unwrap();
        for (id, username) in [("one", "owner-one"), ("two", "owner-two")] {
            let result = sqlx::query("INSERT INTO users(id,username,password_hash,role,created_at,updated_at) VALUES (?,?,?,'owner',?,?)")
                .bind(id).bind(username).bind("hash").bind("now").bind("now").execute(&pool).await;
            if id == "one" {
                assert!(result.is_ok());
            } else {
                assert!(result.is_err());
            }
        }
    }
}
