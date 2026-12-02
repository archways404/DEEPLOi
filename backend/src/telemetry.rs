use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

use axum::{
    extract::{Request, State},
    middleware::Next,
    response::Response,
};
use chrono::Utc;
use serde::Serialize;
use tokio::sync::{RwLock, broadcast};
use uuid::Uuid;

use crate::AppState;

#[derive(Clone)]
pub struct Telemetry {
    events: Arc<RwLock<VecDeque<TrafficEvent>>>,
    sender: broadcast::Sender<String>,
    total: Arc<AtomicU64>,
    errors: Arc<AtomicU64>,
    in_flight: Arc<AtomicU64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TrafficEvent {
    pub id: String,
    pub method: String,
    pub path: String,
    pub status: u16,
    pub duration_ms: f64,
    pub occurred_at: String,
}

#[derive(Debug, Serialize)]
pub struct TrafficSnapshot {
    pub total_requests: u64,
    pub error_requests: u64,
    pub in_flight: u64,
    pub recent: Vec<TrafficEvent>,
}

impl Telemetry {
    pub fn new() -> Self {
        let (sender, _) = broadcast::channel(1024);
        Self {
            events: Arc::new(RwLock::new(VecDeque::with_capacity(512))),
            sender,
            total: Arc::new(AtomicU64::new(0)),
            errors: Arc::new(AtomicU64::new(0)),
            in_flight: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<String> {
        self.sender.subscribe()
    }

    pub async fn record(&self, event: TrafficEvent) {
        self.total.fetch_add(1, Ordering::Relaxed);
        if event.status >= 500 {
            self.errors.fetch_add(1, Ordering::Relaxed);
        }
        let payload = serde_json::to_string(&event).unwrap_or_else(|_| "{}".into());
        {
            let mut events = self.events.write().await;
            if events.len() == 512 {
                events.pop_front();
            }
            events.push_back(event);
        }
        let _ = self.sender.send(payload);
    }

    pub async fn snapshot(&self, limit: usize) -> TrafficSnapshot {
        let events = self.events.read().await;
        let recent = events.iter().rev().take(limit.min(512)).cloned().collect();
        TrafficSnapshot {
            total_requests: self.total.load(Ordering::Relaxed),
            error_requests: self.errors.load(Ordering::Relaxed),
            in_flight: self.in_flight.load(Ordering::Relaxed),
            recent,
        }
    }
}

impl Default for Telemetry {
    fn default() -> Self {
        Self::new()
    }
}

pub async fn record_request(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    if state.config.public_demo {
        return next.run(request).await;
    }
    let method = request.method().to_string();
    let path = request.uri().path().to_owned();
    let started = Instant::now();
    state.telemetry.in_flight.fetch_add(1, Ordering::Relaxed);
    let response = next.run(request).await;
    state.telemetry.in_flight.fetch_sub(1, Ordering::Relaxed);
    state
        .telemetry
        .record(TrafficEvent {
            id: Uuid::now_v7().to_string(),
            method,
            path,
            status: response.status().as_u16(),
            duration_ms: started.elapsed().as_secs_f64() * 1000.0,
            occurred_at: Utc::now().to_rfc3339(),
        })
        .await;
    response
}
