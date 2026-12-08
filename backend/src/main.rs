use std::{
    sync::{Arc, atomic::AtomicI64},
    time::Duration,
};

use anyhow::Result;
use axum::{
    Json, Router,
    extract::Request,
    http::{HeaderValue, Method, StatusCode, header},
    middleware,
    response::{IntoResponse, Response},
    routing::get,
};
use deplj::{
    AppState, api, config::Config, db, host_client, jobs, security::SecretVault, telemetry,
};
use serde_json::json;
use tokio::signal;
use tower_http::{
    catch_panic::CatchPanicLayer,
    compression::CompressionLayer,
    limit::RequestBodyLimitLayer,
    services::{ServeDir, ServeFile},
    set_header::SetResponseHeaderLayer,
    trace::TraceLayer,
};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if let [operation, database, key] = args.as_slice()
        && operation == "verify-recovery"
    {
        return verify_recovery(database.as_ref(), key.as_ref()).await;
    }
    anyhow::ensure!(
        args.is_empty(),
        "Usage: deplj [verify-recovery DATABASE MASTER_KEY_FILE]"
    );
    dotenvy::dotenv().ok();
    init_tracing();
    let mut config = Config::from_env()?;
    let demo_directory = config.public_demo.then(tempfile::tempdir).transpose()?;
    if let Some(directory) = &demo_directory {
        config.data_dir = directory.path().to_owned();
        config.database_url = format!(
            "sqlite://{}?mode=rwc",
            config.data_dir.join("deplj.db").display()
        );
    }
    let config = Arc::new(config);
    let db = db::connect(&config).await?;
    let vault = Arc::new(if config.public_demo {
        SecretVault::ephemeral()
    } else {
        SecretVault::load(&config)?
    });
    let (events, _) = tokio::sync::broadcast::channel(512);
    let http = reqwest::Client::builder()
        .user_agent(format!("DEEPLOi/{}", deplj::VERSION))
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .build()?;
    let state = AppState {
        config: config.clone(),
        db,
        vault,
        events,
        http,
        worker_heartbeat: Arc::new(AtomicI64::new(0)),
        telemetry: telemetry::Telemetry::new(),
    };
    if !config.public_demo {
        deplj::notifications::start(state.clone()).await?;
        jobs::spawn(state.clone());
        deplj::local_k3s::spawn(state.clone());
    }

    let index = config.frontend_dist.join("index.html");
    let static_files =
        ServeDir::new(&config.frontend_dist).not_found_service(ServeFile::new(index));
    let app = Router::new()
        .nest("/api", api::router(state.clone()))
        .route("/health/live", get(live))
        .route("/health/ready", get({
            let state = state.clone();
            move || ready(state)
        }))
        .fallback_service(static_files)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            telemetry::record_request,
        ))
        .layer(SetResponseHeaderLayer::if_not_present(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("default-src 'self'; connect-src 'self'; img-src 'self' data:; style-src 'self'; script-src 'self'; frame-ancestors 'none'; base-uri 'self'; form-action 'self'; object-src 'none'"),
        ))
        .layer(SetResponseHeaderLayer::if_not_present(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(SetResponseHeaderLayer::if_not_present(
            header::X_FRAME_OPTIONS,
            HeaderValue::from_static("DENY"),
        ))
        .layer(RequestBodyLimitLayer::new(2 * 1024 * 1024))
        .layer(middleware::from_fn(request_deadline))
        .layer(CompressionLayer::new())
        .layer(CatchPanicLayer::new())
        .layer(TraceLayer::new_for_http().make_span_with(|request: &Request| {
            tracing::debug_span!("request", method = %request.method(), path = request.uri().path())
        }));

    let listener = tokio::net::TcpListener::bind(config.bind).await?;
    tracing::info!(address = %config.bind, "DEEPLOi listening");
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

async fn verify_recovery(database: &std::path::Path, key: &std::path::Path) -> Result<()> {
    use sqlx::{Connection, Row, sqlite::SqliteConnectOptions};

    let vault = SecretVault::from_key_file(key)?;
    let mut connection = sqlx::SqliteConnection::connect_with(
        &SqliteConnectOptions::new()
            .filename(database)
            .read_only(true)
            .immutable(true),
    )
    .await?;
    let integrity: String = sqlx::query_scalar("PRAGMA quick_check")
        .fetch_one(&mut connection)
        .await?;
    anyhow::ensure!(integrity == "ok", "SQLite integrity check failed");
    let owner: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE role='owner')")
        .fetch_one(&mut connection)
        .await?;
    anyhow::ensure!(owner, "The snapshot has no installation owner");

    let credential = sqlx::query("SELECT nonce, ciphertext FROM secrets ORDER BY id LIMIT 1")
        .fetch_optional(&mut connection)
        .await?;
    if let Some(credential) = credential {
        vault.decrypt(
            credential.try_get("nonce")?,
            credential.try_get("ciphertext")?,
        )?;
        println!("Database, owner, and stored credential verified.");
    } else {
        println!("Database and owner verified. The snapshot contains no stored credential.");
    }
    Ok(())
}

async fn live() -> Json<serde_json::Value> {
    Json(json!({"status":"alive"}))
}

async fn request_deadline(request: Request, next: middleware::Next) -> Response {
    let duration = request_timeout(request.method(), request.uri().path());
    match tokio::time::timeout(duration, next.run(request)).await {
        Ok(response) => response,
        Err(_) => StatusCode::REQUEST_TIMEOUT.into_response(),
    }
}

fn request_timeout(method: &Method, path: &str) -> Duration {
    let managed_namespace_apply = path
        .strip_prefix("/api/clusters/")
        .and_then(|remaining| remaining.split_once('/'))
        .is_some_and(|(cluster_id, operation)| {
            !cluster_id.is_empty() && operation == "namespace-grants"
        });
    if method == Method::POST
        && (matches!(
            path,
            "/api/managed-host/execute" | "/api/managed-host/verify" | "/api/managed-host/register"
        ) || managed_namespace_apply)
    {
        return host_client::HOST_MUTATION_TIMEOUT + Duration::from_secs(10);
    }
    Duration::from_secs(60)
}

async fn ready(state: AppState) -> (StatusCode, Json<serde_json::Value>) {
    let database = sqlx::query_scalar::<_, i64>("SELECT 1")
        .fetch_one(&state.db)
        .await
        .is_ok();
    let worker = state.worker_is_healthy();
    let ready = database && (worker || state.config.public_demo);
    let status = if ready {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (
        status,
        Json(
            json!({"status":if ready{"ready"}else{"not_ready"},"database":database,"worker":worker}),
        ),
    )
}

fn init_tracing() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| "deplj=info,tower_http=info".into());
    let format = tracing_subscriber::fmt::layer().with_target(false).json();
    tracing_subscriber::registry()
        .with(filter)
        .with(format)
        .init();
}

async fn shutdown_signal() {
    let ctrl_c = async { signal::ctrl_c().await.expect("install Ctrl+C handler") };
    #[cfg(unix)]
    let terminate = async {
        signal::unix::signal(signal::unix::SignalKind::terminate())
            .expect("install SIGTERM handler")
            .recv()
            .await;
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! { _ = ctrl_c => {}, _ = terminate => {} }
    tracing::info!("shutdown signal received");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_typed_host_mutations_use_the_long_helper_deadline() {
        for path in [
            "/api/managed-host/execute",
            "/api/managed-host/verify",
            "/api/managed-host/register",
            "/api/clusters/lab/namespace-grants",
        ] {
            assert!(request_timeout(&Method::POST, path) > host_client::HOST_MUTATION_TIMEOUT);
            assert_eq!(request_timeout(&Method::GET, path), Duration::from_secs(60));
        }
        for path in [
            "/api/clusters/lab/namespace-grants/plan",
            "/api/managed-host/plan",
            "/api/clusters/lab/applications/apply",
        ] {
            assert_eq!(
                request_timeout(&Method::POST, path),
                Duration::from_secs(60)
            );
        }
    }
}
