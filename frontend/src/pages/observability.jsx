import { useEffect, useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { ArrowRight, Box, Boxes, CircleGauge, Database, HardDrive, MemoryStick, Network, Radio, Route } from 'lucide-react'
import { queries } from '../lib/api'
import { useAuth } from '../app/providers'
import { Card, ErrorState, LoadingState, SelectField, Status } from '../components/ui'
import { formatTime } from '../lib/utils'
import { LiveTerminal } from '../components/live-terminal'

export function ObservabilityPage() {
  const publicDemo = Boolean(useAuth().bootstrap?.public_demo)
  const metrics = useQuery({ queryKey: ['observability'], queryFn: queries.observability, refetchInterval: 5_000 })
  const routes = useQuery({ queryKey: ['routes'], queryFn: queries.routes })
  const deployments = useQuery({ queryKey: ['deployments'], queryFn: queries.deployments, refetchInterval: 5_000 })
  const projects = useQuery({ queryKey: ['projects'], queryFn: queries.projects })
  const [projectId, setProjectId] = useState('all')
  const consoleOutput = useQuery({ queryKey: ['console', projectId], queryFn: () => queries.console(projectId === 'all' ? null : projectId) })
  const [liveTraffic, setLiveTraffic] = useState([])
  useEffect(() => {
    if (publicDemo) return
    const stream = new EventSource('/api/traffic/events')
    stream.onmessage = (event) => {
      try { const item = JSON.parse(event.data); setLiveTraffic((current) => [item, ...current.filter((entry) => entry.id !== item.id)].slice(0, 100)) } catch { /* malformed telemetry is ignored */ }
    }
    return () => stream.close()
  }, [publicDemo])
  if (metrics.isLoading || routes.isLoading || deployments.isLoading || projects.isLoading) return <LoadingState label="Starting observability" />
  if (metrics.error || routes.error || deployments.error || projects.error) return <ErrorState error={metrics.error || routes.error || deployments.error || projects.error} />
  const data = metrics.data
  const traffic = mergeTraffic(liveTraffic, data.traffic.recent)
  return <div className="space-y-8 signal-in">
    <header><div className="mb-4 flex items-center gap-3"><span className="font-mono text-[0.6875rem] font-semibold uppercase tracking-[0.16em] text-accent">Observe</span><span className="h-px w-12 bg-border-strong" /></div><h1 className="max-w-[19ch] text-balance text-5xl font-semibold tracking-[-0.055em] sm:text-6xl">Follow the request through the system.</h1><p className="mt-5 max-w-[68ch] text-sm leading-6 text-muted">Live request metadata, runtime output, route topology, process resource use, container statistics, and SQLite pressure in one operator workspace.</p></header>

    <section className="grid gap-4 sm:grid-cols-2 xl:grid-cols-4"><MetricCard icon={CircleGauge} label="Host CPU" value={formatPercent(data.host.cpu_percent)} meter={data.host.cpu_percent} detail={`DEEPLOi process ${formatPercent(data.host.process.cpu_percent)}`} /><MetricCard icon={MemoryStick} label="Host memory" value={formatBytes(data.host.memory_used_bytes)} meter={percent(data.host.memory_used_bytes, data.host.memory_total_bytes)} detail={`${formatBytes(data.host.memory_total_bytes)} available to host`} /><MetricCard icon={HardDrive} label="Process disk writes" value={formatBytes(data.host.process.disk_written_bytes)} detail={`${formatBytes(data.host.process.disk_read_bytes)} read since start`} /><MetricCard icon={Database} label="SQLite latency" value={`${Number(data.database.query_latency_ms).toFixed(2)} ms`} detail={`${data.database.pool_size - data.database.pool_idle}/${data.database.pool_size} pooled connections busy`} /></section>

    <section className="grid gap-4 xl:grid-cols-[minmax(0,1.2fr)_minmax(22rem,0.8fr)]">
      <Card className="overflow-hidden p-0"><div className="flex flex-wrap items-center justify-between gap-3 border-b px-5 py-4"><div><div className="flex items-center gap-2"><Radio className="size-4 text-success" /><h2 className="font-semibold">{publicDemo ? 'Sample request stream' : 'Live request stream'}</h2></div><p className="mt-1 text-xs text-muted">Metadata only. Bodies, headers, cookies, and credentials are never captured.</p></div><div className="flex gap-4 font-mono text-xs text-muted"><span>{data.traffic.in_flight} in flight</span><span>{data.traffic.total_requests} observed</span></div></div><div className="scroll-cue max-h-[28rem] overflow-auto"><table className="w-full min-w-[42rem] text-left"><thead className="sticky top-0 bg-surface-muted font-mono text-[0.625rem] uppercase tracking-[0.1em] text-muted"><tr><th className="px-4 py-3">Time</th><th className="px-4 py-3">Method</th><th className="px-4 py-3">Path</th><th className="px-4 py-3">Status</th><th className="px-4 py-3 text-right">Duration</th></tr></thead><tbody className="divide-y">{traffic.map((event) => <tr key={event.id} className="font-mono text-xs"><td className="whitespace-nowrap px-4 py-3 text-muted">{formatTime(event.occurred_at)}</td><td className="px-4 py-3 font-semibold">{event.method}</td><td className="max-w-md truncate px-4 py-3 text-muted">{event.path}</td><td className={`px-4 py-3 font-semibold ${event.status >= 500 ? 'text-danger' : event.status >= 400 ? 'text-warning' : 'text-success'}`}>{event.status}</td><td className="px-4 py-3 text-right text-muted">{Number(event.duration_ms).toFixed(1)} ms</td></tr>)}</tbody></table></div></Card>
      <Card tone="inset"><div className="flex items-center gap-2"><Database className="size-4 text-accent" /><h2 className="font-semibold">Database pressure</h2></div><div className="mt-5 grid gap-4"><DataRow label="Engine" value={`${data.database.engine} / ${data.database.journal_mode}`} /><DataRow label="Database" value={formatBytes(data.database.database_bytes)} /><DataRow label="Write-ahead log" value={formatBytes(data.database.wal_bytes)} /><DataRow label="Allocated pages" value={data.database.page_count.toLocaleString()} /><DataRow label="Free pages" value={data.database.free_pages.toLocaleString()} /></div><p className="mt-6 text-xs leading-5 text-muted">SQLite has no server-side query scheduler. Pool occupancy, probe latency, page counts, and WAL growth are the available control-plane load signals.</p></Card>
    </section>

    <RouteMap routes={routes.data.items} deployments={deployments.data.items} />

    <section><div className="mb-4 flex flex-wrap items-end justify-between gap-4"><div><p className="font-mono text-[0.6875rem] font-semibold uppercase tracking-[0.12em] text-muted">Runtime output</p><h2 className="mt-2 text-2xl font-semibold tracking-tight">Combined live terminal</h2><p className="mt-2 max-w-[65ch] text-sm text-muted">Follow every runtime together or isolate one project and source.</p></div><div className="w-full sm:w-64"><SelectField label="Project filter" value={projectId} onChange={setProjectId} options={[{ value: 'all', label: 'Entire installation' }, ...projects.data.items.map((project) => ({ value: project.id, label: project.name }))]} /></div></div>{consoleOutput.isLoading ? <LoadingState label="Reading runtime output" /> : consoleOutput.error ? <ErrorState error={consoleOutput.error} /> : <LiveTerminal key={projectId} title={projectId === 'all' ? 'deplj.all-runtimes' : 'deplj.project-runtime'} initialEntries={consoleOutput.data.items} streamUrl={`/api/console/events?tail=500${projectId === 'all' ? '' : `&project_id=${encodeURIComponent(projectId)}`}`} />}</section>

    <section><div className="mb-4"><p className="font-mono text-[0.6875rem] font-semibold uppercase tracking-[0.12em] text-muted">Runtime resources</p><h2 className="mt-2 text-2xl font-semibold tracking-tight">Container samples</h2></div>{data.containers.available ? <div className="grid gap-3 lg:grid-cols-2">{data.containers.items.map((container) => <Card key={container.name} className="grid gap-4 sm:grid-cols-[1fr_auto]"><div><p className="font-mono text-sm font-semibold">{container.name}</p><p className="mt-2 text-xs text-muted">Memory {container.memory} · Network {container.network_io} · Block {container.block_io}</p></div><Status value="running" className="self-start" /></Card>)}</div> : <Card tone="inset"><p className="text-sm font-semibold">Docker resource samples unavailable</p><p className="mt-2 text-xs text-muted">{data.containers.detail}</p></Card>}</section>
  </div>
}

function MetricCard({ icon: Icon, label, value, detail, meter }) { return <Card><div className="flex items-center justify-between"><Icon className="size-4 text-muted" /><span className="font-mono text-[0.625rem] uppercase tracking-[0.1em] text-subtle">Live</span></div><p className="mt-5 font-mono text-2xl font-semibold tracking-[-0.04em]">{value}</p><p className="mt-1 text-xs font-semibold">{label}</p>{Number.isFinite(meter) && <div className="mt-4 h-1.5 overflow-hidden rounded-full bg-surface-inset"><span className="block h-full rounded-full bg-accent" style={{ width: `${Math.min(100, Math.max(0, meter))}%` }} /></div>}<p className="mt-3 text-[0.6875rem] leading-5 text-muted">{detail}</p></Card> }

function RouteMap({ routes, deployments }) {
  return <section><div className="mb-4"><p className="font-mono text-[0.6875rem] font-semibold uppercase tracking-[0.12em] text-muted">Observed topology</p><h2 className="mt-2 text-2xl font-semibold tracking-tight">Request routing</h2></div><div className="grid gap-3">{routes.map((route) => { const deployment = deployments.find((item) => item.environment_name === route.environment_name && item.project_name === route.project_name && item.active); return <Card key={route.id} className="scroll-cue overflow-x-auto p-4"><div className="flex min-w-[44rem] items-center gap-3"><FlowNode icon={Network} label={route.domain} detail="Public request" /><ArrowRight className="size-4 shrink-0 text-subtle" /><FlowNode icon={Route} label={route.protection_mode === 'voidauth' ? 'VoidAuth + Nginx' : 'Nginx route'} detail={`${route.path} / ${route.tls_mode} TLS`} /><ArrowRight className="size-4 shrink-0 text-subtle" /><FlowNode icon={deployment?.engine === 'kubernetes' ? Boxes : Box} label={`${route.project_name} / ${route.environment_name}`} detail={deployment ? `${deployment.engine} · ${deployment.service_count} service${deployment.service_count === 1 ? '' : 's'}` : 'No active runtime observed'} /><ArrowRight className="size-4 shrink-0 text-subtle" /><span className="ml-auto"><Status value={route.status} /></span></div></Card> })}</div></section>
}

function FlowNode({ icon: Icon, label, detail }) { return <div className="flex min-w-0 flex-1 items-center gap-3"><span className="grid size-9 shrink-0 place-items-center rounded-[var(--radius-sm)] bg-surface-muted text-muted"><Icon className="size-4" /></span><div className="min-w-0"><p className="truncate text-sm font-semibold">{label}</p><p className="mt-1 truncate font-mono text-[0.6875rem] text-muted">{detail}</p></div></div> }

function DataRow({ label, value }) { return <div className="flex items-center justify-between gap-4 border-t pt-3 text-xs"><span className="text-muted">{label}</span><span className="font-mono font-semibold">{value}</span></div> }
function percent(value, total) { return total ? (value / total) * 100 : 0 }
function formatPercent(value) { return `${Number(value || 0).toFixed(1)}%` }
function formatBytes(value) { const amount = Number(value || 0); if (amount >= 1024 ** 3) return `${(amount / 1024 ** 3).toFixed(1)} GiB`; if (amount >= 1024 ** 2) return `${(amount / 1024 ** 2).toFixed(1)} MiB`; if (amount >= 1024) return `${(amount / 1024).toFixed(1)} KiB`; return `${amount} B` }
function mergeTraffic(live, snapshot) { const seen = new Set(); return [...live, ...(snapshot || [])].filter((event) => { if (seen.has(event.id)) return false; seen.add(event.id); return true }).slice(0, 100) }
