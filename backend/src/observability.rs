use std::{fs, time::Instant};

use anyhow::Result;
use serde_json::{Value, json};
use sqlx::Row;
use sysinfo::{Disks, ProcessesToUpdate, System, get_current_pid};

use crate::AppState;

pub async fn snapshot(state: &AppState) -> Result<Value> {
    let host = tokio::task::spawn_blocking(host_snapshot).await??;
    let database = database_snapshot(state).await?;
    let containers = container_snapshot().await;
    let traffic = serde_json::to_value(state.telemetry.snapshot(100).await)?;
    Ok(json!({
        "host":host,
        "database":database,
        "containers":containers,
        "kubernetes_metrics":{"available":false,"detail":"Connect Metrics Server to enable pod CPU and memory samples."},
        "traffic":traffic,
        "observed_at":chrono::Utc::now().to_rfc3339()
    }))
}

fn host_snapshot() -> Result<Value> {
    let mut system = System::new_all()?;
    system.refresh_cpu_usage();
    std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
    system.refresh_cpu_usage();
    system.refresh_memory();
    let pid = get_current_pid().ok();
    system.refresh_processes(ProcessesToUpdate::All, true);
    let process = pid.and_then(|pid| system.process(pid));
    let process_disk = process.map(|process| process.disk_usage());
    let disks = Disks::new_with_refreshed_list().ok();
    let (disk_total, disk_available) = disks
        .as_ref()
        .map(|disks| {
            disks
                .iter()
                .fold((0_u64, 0_u64), |(total, available), disk| {
                    (
                        total.saturating_add(disk.total_space()),
                        available.saturating_add(disk.available_space()),
                    )
                })
        })
        .unwrap_or_default();
    Ok(json!({
        "cpu_percent":system.global_cpu_usage(),
        "memory_used_bytes":system.used_memory(),
        "memory_total_bytes":system.total_memory(),
        "disk_total_bytes":disk_total,
        "disk_available_bytes":disk_available,
        "process":{
            "cpu_percent":process.map(|process|process.cpu_usage()),
            "memory_bytes":process.map(|process|process.memory()),
            "disk_read_bytes":process_disk.map(|usage|usage.total_read_bytes),
            "disk_written_bytes":process_disk.map(|usage|usage.total_written_bytes)
        }
    }))
}

async fn database_snapshot(state: &AppState) -> Result<Value> {
    let started = Instant::now();
    sqlx::query_scalar::<_, i64>("SELECT 1")
        .fetch_one(&state.db)
        .await?;
    let latency_ms = started.elapsed().as_secs_f64() * 1000.0;
    let page_count: i64 = sqlx::query_scalar("PRAGMA page_count")
        .fetch_one(&state.db)
        .await?;
    let page_size: i64 = sqlx::query_scalar("PRAGMA page_size")
        .fetch_one(&state.db)
        .await?;
    let free_pages: i64 = sqlx::query_scalar("PRAGMA freelist_count")
        .fetch_one(&state.db)
        .await?;
    let journal_mode: String = sqlx::query("PRAGMA journal_mode")
        .fetch_one(&state.db)
        .await?
        .get(0);
    let wal_bytes = fs::metadata(state.config.data_dir.join("deplj.db-wal"))
        .map(|metadata| metadata.len())
        .unwrap_or_default();
    Ok(json!({
        "engine":"SQLite",
        "query_latency_ms":latency_ms,
        "pool_size":state.db.size(),
        "pool_idle":state.db.num_idle(),
        "page_count":page_count,
        "free_pages":free_pages,
        "database_bytes":page_count.saturating_mul(page_size),
        "wal_bytes":wal_bytes,
        "journal_mode":journal_mode
    }))
}

async fn container_snapshot() -> Value {
    let output = tokio::process::Command::new("docker")
        .args(["stats", "--no-stream", "--format", "{{json .}}"])
        .output()
        .await;
    let Ok(output) = output else {
        return json!({"available":false,"detail":"Docker CLI is not available.","items":[]});
    };
    if !output.status.success() {
        return json!({"available":false,"detail":String::from_utf8_lossy(&output.stderr).trim(),"items":[]});
    }
    let items = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .map(|value| json!({
            "name":value.get("Name").and_then(Value::as_str),
            "cpu_percent":value.get("CPUPerc").and_then(Value::as_str).and_then(parse_percent),
            "memory":value.get("MemUsage").and_then(Value::as_str),
            "memory_percent":value.get("MemPerc").and_then(Value::as_str).and_then(parse_percent),
            "network_io":value.get("NetIO").and_then(Value::as_str),
            "block_io":value.get("BlockIO").and_then(Value::as_str),
            "pids":value.get("PIDs").and_then(Value::as_str)
        }))
        .collect::<Vec<_>>();
    json!({"available":true,"detail":null,"items":items})
}

fn parse_percent(value: &str) -> Option<f64> {
    value.trim_end_matches('%').trim().parse().ok()
}
