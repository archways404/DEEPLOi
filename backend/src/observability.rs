use std::{collections::BTreeMap, fs, time::Instant};

use anyhow::Result;
use serde_json::{Value, json};
use sqlx::Row;
use sysinfo::{Disks, ProcessesToUpdate, System, get_current_pid};

use crate::{AppState, adapters};

pub fn demo_snapshot() -> Value {
    let now = chrono::Utc::now();
    json!({
        "host":{
            "cpu_percent":21.4,"memory_used_bytes":2952790016_u64,"memory_total_bytes":8589934592_u64,
            "process":{"cpu_percent":3.2,"disk_read_bytes":50331648,"disk_written_bytes":12582912}
        },
        "database":{
            "engine":"SQLite","journal_mode":"wal","query_latency_ms":0.42,"pool_size":8,"pool_idle":6,
            "database_bytes":2097152,"wal_bytes":262144,"page_count":512,"free_pages":12
        },
        "containers":{"available":true,"items":[
            {"name":"launchpad-web","memory":"286 MiB","network_io":"12 MB / 4 MB","block_io":"18 MB / 4 MB"},
            {"name":"orbit-api","memory":"418 MiB","network_io":"7 MB / 2 MB","block_io":"24 MB / 9 MB"}
        ]},
        "traffic":demo_traffic_snapshot(),
        "observed_at":now
    })
}

pub fn demo_traffic_snapshot() -> Value {
    let now = chrono::Utc::now();
    json!({"in_flight":1,"total_requests":248,"error_requests":1,"recent":[
        {"id":"demo-request-3","method":"GET","path":"/api/health","status":200,"duration_ms":4.3,"occurred_at":now},
        {"id":"demo-request-2","method":"GET","path":"/api/orders","status":503,"duration_ms":68.5,"occurred_at":now - chrono::Duration::seconds(4)},
        {"id":"demo-request-1","method":"GET","path":"/","status":200,"duration_ms":12.8,"occurred_at":now - chrono::Duration::seconds(8)}
    ]})
}

pub async fn snapshot(state: &AppState) -> Result<Value> {
    let host = tokio::task::spawn_blocking(host_snapshot).await??;
    let database = database_snapshot(state).await?;
    let containers = docker_snapshot(state, None).await;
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

pub async fn docker_snapshot(state: &AppState, context: Option<&str>) -> Value {
    let context_args = context
        .map(|name| vec!["--context".to_owned(), name.to_owned()])
        .unwrap_or_default();
    let mut stats_args = context_args.clone();
    stats_args.extend([
        "stats".into(),
        "--no-stream".into(),
        "--format".into(),
        "{{json .}}".into(),
    ]);
    let mut storage_args = context_args;
    storage_args.extend([
        "system".into(),
        "df".into(),
        "--format".into(),
        "{{json .}}".into(),
    ]);
    let env = BTreeMap::new();
    let (stats, storage) = tokio::join!(
        adapters::run_safe(
            "docker",
            &stats_args,
            &state.config.data_dir,
            &env,
            std::time::Duration::from_secs(15),
        ),
        adapters::run_safe(
            "docker",
            &storage_args,
            &state.config.data_dir,
            &env,
            std::time::Duration::from_secs(15),
        )
    );
    let Ok(stats) = stats else {
        return json!({"available":false,"detail":"Docker CLI is unavailable or the engine probe timed out.","items":[],"summary":empty_docker_summary(),"storage":[]});
    };
    if !stats.success {
        return json!({"available":false,"detail":bounded_detail(&stats.stderr),"items":[],"summary":empty_docker_summary(),"storage":[]});
    }
    let items = stats
        .stdout
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .map(normalize_container_stats)
        .collect::<Vec<_>>();
    let storage = storage
        .ok()
        .filter(|output| output.success)
        .map(|output| {
            output
                .stdout
                .lines()
                .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                .map(|item| {
                    json!({
                        "type":item.get("Type").and_then(Value::as_str),
                        "total":item.get("TotalCount").and_then(Value::as_str),
                        "active":item.get("Active").and_then(Value::as_str),
                        "size":item.get("Size").and_then(Value::as_str),
                        "size_bytes":item.get("Size").and_then(Value::as_str).and_then(parse_byte_amount),
                        "reclaimable":item.get("Reclaimable").and_then(Value::as_str),
                    })
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let summary = summarize_containers(&items);
    json!({"available":true,"detail":null,"items":items,"summary":summary,"storage":storage,"observed_at":chrono::Utc::now().to_rfc3339()})
}

fn parse_percent(value: &str) -> Option<f64> {
    value.trim_end_matches('%').trim().parse().ok()
}

fn normalize_container_stats(value: Value) -> Value {
    let memory = value.get("MemUsage").and_then(Value::as_str);
    let (memory_used_bytes, memory_limit_bytes) = memory.map(parse_io_pair).unwrap_or_default();
    let network = value.get("NetIO").and_then(Value::as_str);
    let (network_rx_bytes, network_tx_bytes) = network.map(parse_io_pair).unwrap_or_default();
    let block = value.get("BlockIO").and_then(Value::as_str);
    let (block_read_bytes, block_write_bytes) = block.map(parse_io_pair).unwrap_or_default();
    json!({
        "name":value.get("Name").and_then(Value::as_str),
        "cpu_percent":value.get("CPUPerc").and_then(Value::as_str).and_then(parse_percent),
        "memory":memory,
        "memory_used_bytes":memory_used_bytes,
        "memory_limit_bytes":memory_limit_bytes,
        "memory_percent":value.get("MemPerc").and_then(Value::as_str).and_then(parse_percent),
        "network_io":network,
        "network_rx_bytes":network_rx_bytes,
        "network_tx_bytes":network_tx_bytes,
        "block_io":block,
        "block_read_bytes":block_read_bytes,
        "block_write_bytes":block_write_bytes,
        "pids":value.get("PIDs").and_then(Value::as_str).and_then(|value|value.parse::<u64>().ok())
    })
}

fn summarize_containers(items: &[Value]) -> Value {
    let sum = |field: &str| {
        items
            .iter()
            .filter_map(|item| item.get(field).and_then(Value::as_u64))
            .sum::<u64>()
    };
    let cpu_percent = items
        .iter()
        .filter_map(|item| item.get("cpu_percent").and_then(Value::as_f64))
        .sum::<f64>();
    json!({
        "container_count":items.len(),
        "cpu_percent":cpu_percent,
        "memory_used_bytes":sum("memory_used_bytes"),
        "network_rx_bytes":sum("network_rx_bytes"),
        "network_tx_bytes":sum("network_tx_bytes"),
        "block_read_bytes":sum("block_read_bytes"),
        "block_write_bytes":sum("block_write_bytes"),
        "pids":sum("pids")
    })
}

fn empty_docker_summary() -> Value {
    json!({"container_count":0,"cpu_percent":0.0,"memory_used_bytes":0,"network_rx_bytes":0,"network_tx_bytes":0,"block_read_bytes":0,"block_write_bytes":0,"pids":0})
}

fn parse_io_pair(value: &str) -> (Option<u64>, Option<u64>) {
    let mut sides = value.split('/').map(str::trim);
    (
        sides.next().and_then(parse_byte_amount),
        sides.next().and_then(parse_byte_amount),
    )
}

fn parse_byte_amount(value: &str) -> Option<u64> {
    let value = value.split_whitespace().next()?;
    let split = value
        .find(|character: char| !character.is_ascii_digit() && character != '.')
        .unwrap_or(value.len());
    let amount = value[..split].parse::<f64>().ok()?;
    let unit = value[split..].to_ascii_lowercase();
    let multiplier = match unit.as_str() {
        "" | "b" => 1_f64,
        "kb" => 1_000_f64,
        "mb" => 1_000_000_f64,
        "gb" => 1_000_000_000_f64,
        "tb" => 1_000_000_000_000_f64,
        "kib" => 1_024_f64,
        "mib" => 1_048_576_f64,
        "gib" => 1_073_741_824_f64,
        "tib" => 1_099_511_627_776_f64,
        _ => return None,
    };
    Some((amount * multiplier).round() as u64)
}

fn bounded_detail(value: &str) -> String {
    value.trim().chars().take(2048).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn docker_units_and_io_pairs_are_normalized() {
        assert_eq!(parse_byte_amount("1.5GiB"), Some(1_610_612_736));
        assert_eq!(parse_byte_amount("42.1MB (20%)"), Some(42_100_000));
        assert_eq!(
            parse_io_pair("12.4MB / 8KiB"),
            (Some(12_400_000), Some(8_192))
        );
        assert_eq!(parse_byte_amount("--"), None);
    }
}
