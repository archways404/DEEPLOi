use std::{
    sync::{Arc, atomic::AtomicI64},
    time::Duration,
};

use anyhow::Result;
use axum::{
    Json, Router,
    http::{HeaderValue, StatusCode, header},
    middleware,
    routing::get,
};
use deplj::{AppState, api, config::Config, db, jobs, security::SecretVault, telemetry};
use serde_json::json;
use tokio::signal;
use tower_http::{
    catch_panic::CatchPanicLayer,
    compression::CompressionLayer,
    limit::RequestBodyLimitLayer,
    services::{ServeDir, ServeFile},
    set_header::SetResponseHeaderLayer,
    timeout::TimeoutLayer,
    trace::TraceLayer,
};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

#[tokio::main]
async fn main() -> Result<()> {
    dotenvy::dotenv().ok();
    init_tracing();
    let config = Arc::new(Config::from_env()?);
    let db = db::connect(&config).await?;
    let vault = Arc::new(SecretVault::load(&config)?);
    let (events, _) = tokio::sync::broadcast::channel(512);
    let http = reqwest::Client::builder()
        .user_agent(format!("DEPLj/{}", env!("CARGO_PKG_VERSION")))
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
    jobs::spawn(state.clone());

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
        .layer(TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            Duration::from_secs(60),
        ))
        .layer(CompressionLayer::new())
        .layer(CatchPanicLayer::new())
        .layer(TraceLayer::new_for_http());

    let listener = tokio::net::TcpListener::bind(config.bind).await?;
    tracing::info!(address = %config.bind, "DEPLj listening");
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

async fn live() -> Json<serde_json::Value> {
    Json(json!({"status":"alive"}))
}

async fn ready(state: AppState) -> (StatusCode, Json<serde_json::Value>) {
    let database = sqlx::query_scalar::<_, i64>("SELECT 1")
        .fetch_one(&state.db)
        .await
        .is_ok();
    let worker = state.worker_is_healthy();
    let status = if database && worker {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (
        status,
        Json(
            json!({"status":if database && worker{"ready"}else{"not_ready"},"database":database,"worker":worker}),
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
