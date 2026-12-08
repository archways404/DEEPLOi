import { useMutation, useQueries, useQueryClient } from '@tanstack/react-query'
import { useEffect, useState } from 'react'
import { Activity, ArrowRight, Boxes, CheckCircle2, CloudCog, Container, Cpu, HardDrive, MemoryStick, Network, Package, Plus, Server, ShieldCheck, Workflow } from 'lucide-react'
import { Link } from 'react-router'
import { useAuth } from '../app/providers'
import { Button, Card, Dialog, ErrorState, Input, LoadingState, Status } from '../components/ui'
import { BundledHostCapacity } from '../components/bundled-host-capacity'
import { BundledRuntimes } from '../components/bundled-runtimes'
import { api, queries } from '../lib/api'
import { formatTime } from '../lib/utils'

export function DestinationsPage() {
  const auth = useAuth()
  const client = useQueryClient()
  const [serverOpen, setServerOpen] = useState(false)
  const [capacityHistory, setCapacityHistory] = useState({})
  const [serverForm, setServerForm] = useState({ name: 'Edge server', context_name: 'deplj-edge', advertised_address: '192.168.1.20', bind_address: '0.0.0.0' })
  const demoMode = Boolean(auth.bootstrap?.demo_mode)
  const publicDemo = Boolean(auth.bootstrap?.public_demo)
  const [diagnostics, deployments, clusters, dockerDestinations, dockerCapacity] = useQueries({ queries: [
    { queryKey: ['diagnostics'], queryFn: queries.diagnostics, refetchInterval: 15_000 },
    { queryKey: ['deployments'], queryFn: queries.deployments, refetchInterval: 10_000 },
    { queryKey: ['clusters'], queryFn: queries.clusters, refetchInterval: 15_000 },
    { queryKey: ['docker-destinations'], queryFn: queries.dockerDestinations, refetchInterval: 15_000 },
    { queryKey: ['docker-capacity'], queryFn: queries.dockerCapacity, refetchInterval: 8_000 },
  ] })
  const createServer = useMutation({ mutationFn: () => api('/docker-destinations', { body: serverForm }), onSuccess: () => { client.invalidateQueries({ queryKey: ['docker-destinations'] }); setServerOpen(false) } })
  const testServer = useMutation({ mutationFn: (id) => api(`/docker-destinations/${id}/test`, { method: 'POST' }), onSuccess: () => client.invalidateQueries({ queryKey: ['docker-destinations'] }) })
  useEffect(() => {
    if (!dockerCapacity.data?.items) return
    const update = window.setTimeout(() => setCapacityHistory((current) => Object.fromEntries(dockerCapacity.data.items.map((item) => {
        const sample = { at: dockerCapacity.data.observed_at, cpu: Number(item.metrics?.summary?.cpu_percent || 0), memory: Number(item.metrics?.summary?.memory_used_bytes || 0) }
        const previous = current[item.id] || []
        return [item.id, [...previous.filter((entry) => entry.at !== sample.at), sample].slice(-24)]
      }))), 0)
    return () => window.clearTimeout(update)
  }, [dockerCapacity.data, dockerCapacity.dataUpdatedAt])
  if ([diagnostics, deployments, clusters, dockerDestinations].some((query) => query.isLoading)) return <LoadingState label="Loading deployment destinations" />
  const failed = [diagnostics, deployments, clusters, dockerDestinations].find((query) => query.error)
  if (failed) return <ErrorState error={failed.error} retry={() => failed.refetch()} />

  const local = diagnostics.data
  const clusterItems = clusters.data.items || []
  const serverItems = dockerDestinations.data.items || []
  const deploymentItems = deployments.data.items || []
  const active = deploymentItems.filter((item) => item.active || ['active', 'ready', 'verifying'].includes(item.status))
  const docker = local.dependencies.find((item) => item.name === 'docker')
  const dockerReady = demoMode || Boolean(docker?.available)
  const portCapacity = local.port_range.end - local.port_range.start + 1
  const observedServices = active.reduce((total, item) => total + (item.service_count || 0), 0)
  const readyClusters = clusterItems.filter((item) => item.status === 'connected').length
  const readyServers = serverItems.filter((item) => item.status === 'connected').length
  const readyDestinations = (dockerReady ? 1 : 0) + readyServers + readyClusters

  return <div className="space-y-6 signal-in">
    <header className="grid gap-5 xl:grid-cols-[minmax(0,1fr)_auto] xl:items-end">
      <div>
        <div className="mb-3 flex items-center gap-3"><span className="font-mono text-[0.6875rem] font-semibold uppercase tracking-[0.16em] text-accent">Placement control</span><span className="h-px w-10 bg-border-strong" /></div>
        <h1 className="text-4xl font-semibold tracking-[-0.045em] sm:text-5xl">Deployment destinations</h1>
        <p className="mt-3 max-w-[68ch] text-sm leading-6 text-muted">Run on this Docker host, connect another standalone engine, or place a guarded application plan on Kubernetes. Runtime placement stays an explicit per-environment choice.</p>
      </div>
      {!publicDemo && <div className="flex flex-wrap gap-2"><Button variant="secondary" onClick={() => setServerOpen(true)}><Plus className="size-4" aria-hidden="true" />Connect server</Button><LinkButton to="/clusters?connect=true" secondary><Plus className="size-4" aria-hidden="true" />Connect cluster</LinkButton><LinkButton to="/applications"><Package className="size-4" aria-hidden="true" />Deploy application</LinkButton></div>}
    </header>

    {auth.bootstrap?.bundled_runtimes && <>
      <BundledRuntimes clusters={clusterItems} />
      <BundledHostCapacity />
    </>}

    <section className="grid gap-4 xl:grid-cols-[minmax(0,1.35fr)_minmax(20rem,0.65fr)]" aria-labelledby="placement-overview">
      <Card className="overflow-hidden p-0" tone="raised">
        <div className="grid gap-6 p-5 sm:grid-cols-[minmax(0,1fr)_auto] sm:items-center">
          <div>
            <div className="flex flex-wrap items-center gap-2"><Status value={readyDestinations ? 'ready' : 'failed'} /><span className="font-mono text-xs text-muted">{readyDestinations} ready destination{readyDestinations === 1 ? '' : 's'}</span></div>
            <h2 id="placement-overview" className="mt-4 text-2xl font-semibold tracking-tight">Choose placement per application</h2>
            <p className="mt-2 max-w-[58ch] text-sm leading-6 text-muted">Docker keeps setup short. Kubernetes adds scheduling, replicas, and stateful workload controls when the application needs them.</p>
          </div>
          <DestinationGauge ready={readyDestinations} total={1 + serverItems.length + clusterItems.length} />
        </div>
        <div className="grid border-t md:grid-cols-[1fr_auto_1fr] md:items-stretch">
          <PlacementLane icon={Container} label="Direct Docker" detail={`${1 + serverItems.length} standalone engine${serverItems.length ? 's' : ''}`} ready={dockerReady || readyServers > 0} />
          <div className="hidden w-px bg-border md:block" />
          <PlacementLane icon={CloudCog} label="Kubernetes" detail={`${readyClusters} connected clusters`} ready={readyClusters > 0} optional />
        </div>
      </Card>
      <Card tone="inset">
        <div className="flex items-center gap-2"><Workflow className="size-4 text-accent" aria-hidden="true" /><h2 className="font-semibold">One release model</h2></div>
        <div className="mt-5 grid gap-3">
          <FlowStep icon={Package} label="Source" detail="Git, Compose, or OCI digest" />
          <FlowConnector />
          <FlowStep icon={Server} label="Destination" detail="Docker host or cluster" />
          <FlowConnector />
          <FlowStep icon={Network} label="Traffic" detail="Health-gated route switch" />
        </div>
      </Card>
    </section>

    <section aria-labelledby="remote-docker-heading">
      <div className="mb-3 flex flex-wrap items-end justify-between gap-3"><div><p className="font-mono text-[0.6875rem] font-semibold uppercase tracking-[0.14em] text-muted">Remote runtimes</p><h2 id="remote-docker-heading" className="mt-2 text-2xl font-semibold tracking-tight">Standalone Docker servers</h2></div>{!publicDemo && <Button size="sm" variant="secondary" onClick={() => setServerOpen(true)}><Plus className="size-3.5" />Connect server</Button>}</div>
      {serverItems.length ? <div className="grid gap-3 lg:grid-cols-2">{serverItems.map((server) => <Card key={server.id} className="p-5"><div className="flex items-start justify-between gap-4"><span className="grid size-10 place-items-center rounded-[var(--radius-sm)] bg-accent-soft text-accent"><Server className="size-5" aria-hidden="true" /></span><Status value={server.status} /></div><h3 className="mt-5 text-lg font-semibold">{server.name}</h3><p className="mt-2 font-mono text-xs text-muted">{server.advertised_address} · context {server.context_name}</p><div className="mt-5 grid grid-cols-3 gap-3 border-t pt-4"><Fact label="Docker" value={server.docker_version || 'Unknown'} /><Fact label="Bind" value={server.bind_address} /><Fact label="Checked" value={server.last_checked_at ? formatTime(server.last_checked_at) : 'Never'} /></div>{server.last_error && <p className="mt-4 rounded-[var(--radius-sm)] border border-danger/30 bg-danger-soft p-3 text-xs leading-5 text-danger">{server.last_error}</p>}<Button className="mt-4" size="sm" variant="secondary" loading={testServer.isPending && testServer.variables === server.id} onClick={() => testServer.mutate(server.id)}>Test connection</Button></Card>)}</div> : <Card tone="inset"><div className="flex flex-wrap items-center justify-between gap-5"><div className="flex items-start gap-3"><Server className="mt-0.5 size-5 text-muted" aria-hidden="true" /><div><h3 className="font-semibold">Add any Docker Engine</h3><p className="mt-1 max-w-[62ch] text-sm leading-6 text-muted">DEEPLOi uses an isolated Docker context for each server, including contexts backed by SSH or mutual TLS. Releases, rollbacks, cleanup, and logs stay pinned to the selected engine.</p></div></div><Button variant="secondary" onClick={() => setServerOpen(true)}>Connect a server</Button></div></Card>}
    </section>

    <section aria-labelledby="fleet-capacity-heading">
      <div className="mb-3 flex flex-wrap items-end justify-between gap-3"><div><p className="font-mono text-[0.6875rem] font-semibold uppercase tracking-[0.14em] text-muted">Live fleet signal</p><h2 id="fleet-capacity-heading" className="mt-2 text-2xl font-semibold tracking-tight">Docker capacity</h2><p className="mt-2 max-w-[68ch] text-sm leading-6 text-muted">CPU, memory, network, block I/O, storage, and container pressure across the local engine and every connected Docker context.</p></div><span className="flex items-center gap-2 font-mono text-xs text-muted"><span className="size-2 animate-pulse rounded-full bg-success motion-reduce:animate-none" />8s sampling</span></div>
      {dockerCapacity.isLoading ? <LoadingState label="Sampling Docker engines" /> : dockerCapacity.error ? <Card tone="inset"><div className="flex items-start gap-3"><Activity className="mt-0.5 size-5 text-warning" /><div><h3 className="font-semibold">Capacity sampling is unavailable</h3><p className="mt-1 text-sm text-muted">{dockerCapacity.error.message}</p></div></div></Card> : <div className="grid gap-4 [grid-template-columns:repeat(auto-fit,minmax(min(100%,32rem),1fr))]">{dockerCapacity.data.items.map((item) => <DockerCapacityCard key={item.id} engine={item} history={capacityHistory[item.id] || []} />)}</div>}
    </section>

    <section aria-labelledby="local-docker-heading">
      <div className="mb-3 flex flex-wrap items-end justify-between gap-3"><div><p className="font-mono text-[0.6875rem] font-semibold uppercase tracking-[0.14em] text-muted">Standalone runtime</p><h2 id="local-docker-heading" className="mt-2 text-2xl font-semibold tracking-tight">This DEEPLOi host</h2></div><span className="font-mono text-xs text-muted">{local.host_address}</span></div>
      <Card className="overflow-hidden p-0">
        <div className="grid lg:grid-cols-[minmax(0,1.3fr)_minmax(18rem,0.7fr)]">
          <div className="p-5">
            <div className="flex flex-wrap items-start justify-between gap-4"><div className="flex items-start gap-3"><span className="grid size-10 place-items-center rounded-[var(--radius-sm)] bg-accent-soft text-accent"><Container className="size-5" aria-hidden="true" /></span><div><div className="flex flex-wrap items-center gap-2"><h3 className="font-semibold">{demoMode ? 'Simulated Docker Engine' : 'Local Docker Engine'}</h3><Status value={dockerReady ? 'connected' : 'failed'} /></div><p className="mt-1 font-mono text-xs text-muted">{demoMode ? 'Demo inventory · host socket intentionally disconnected' : docker?.version || docker?.detail || 'Docker capability not detected'}</p></div></div><LinkButton to="/deployments" secondary compact>Inspect workloads <ArrowRight className="size-3.5" aria-hidden="true" /></LinkButton></div>
            <div className="mt-6 grid gap-3 sm:grid-cols-3"><Metric icon={Boxes} value={active.length} label="Active deployments" /><Metric icon={Network} value={observedServices} label="Observed services" /><Metric icon={Cpu} value={portCapacity} label="Port slots" /></div>
            <div className="mt-5"><div className="flex items-center justify-between gap-3 text-xs"><span className="font-medium">Allocated service ports</span><span className="font-mono text-muted">{observedServices} / {portCapacity}</span></div><div className="mt-2 h-2 overflow-hidden rounded-full bg-surface-inset" role="meter" aria-label="Allocated service ports" aria-valuemin="0" aria-valuemax={portCapacity} aria-valuenow={observedServices}><span className="block h-full rounded-full bg-accent transition-[width] duration-[var(--duration-normal)] motion-reduce:transition-none" style={{ width: `${Math.max(2, Math.min(100, observedServices / Math.max(1, portCapacity) * 100))}%` }} /></div></div>
          </div>
          <div className="border-t bg-surface-inset p-5 lg:border-l lg:border-t-0"><div className="flex items-center gap-2"><ShieldCheck className="size-4 text-success" aria-hidden="true" /><h3 className="text-sm font-semibold">Runtime policy</h3></div><ul className="mt-4 grid gap-3 text-xs leading-5 text-muted"><Policy>Digest-pinned image inputs</Policy><Policy>CPU, memory, and PID limits</Policy><Policy>Dropped Linux capabilities</Policy><Policy>Health-gated traffic promotion</Policy></ul><p className="mt-5 text-xs text-muted">Port range <span className="font-mono text-foreground">{local.port_range.start}-{local.port_range.end}</span></p></div>
        </div>
      </Card>
    </section>

    <section aria-labelledby="cluster-destinations-heading">
      <div className="mb-3 flex flex-wrap items-end justify-between gap-3"><div><p className="font-mono text-[0.6875rem] font-semibold uppercase tracking-[0.14em] text-muted">Scheduled runtimes</p><h2 id="cluster-destinations-heading" className="mt-2 text-2xl font-semibold tracking-tight">Kubernetes clusters</h2></div><Link to="/clusters" className="inline-flex min-h-8 items-center gap-2 text-xs font-semibold text-accent hover:text-accent-strong">Open Kubernetes workspace <ArrowRight className="size-3.5" aria-hidden="true" /></Link></div>
          {clusterItems.length ? <div className="grid gap-3 lg:grid-cols-2">{clusterItems.map((cluster) => <Link key={cluster.id} to="/clusters" className="group rounded-[var(--radius-lg)] border bg-surface p-5 transition-[background-color,border-color,transform] duration-[var(--duration-fast)] hover:-translate-y-0.5 hover:border-accent/60 hover:bg-surface-raised motion-reduce:transform-none"><div className="flex items-start justify-between gap-4"><span className="grid size-10 place-items-center rounded-[var(--radius-sm)] bg-info-soft text-info"><CloudCog className="size-5" aria-hidden="true" /></span><Status value={cluster.status} /></div><h3 className="mt-5 text-lg font-semibold group-hover:text-accent-strong">{cluster.name}</h3><p className="mt-2 break-all font-mono text-xs text-muted">{cluster.server_url || 'Endpoint stored in kubeconfig'}</p><div className="mt-5 grid grid-cols-3 gap-3 border-t pt-4"><Fact label="Connection" value={`${cluster.ownership_class || 'external'} · ${cluster.distribution || 'generic'}`} /><Fact label="Nodes" value={cluster.node_count ?? 0} /><Fact label="Checked" value={cluster.last_checked_at ? formatTime(cluster.last_checked_at) : 'Never'} /></div></Link>)}</div> : <Card tone="inset"><div className="flex flex-wrap items-center justify-between gap-5"><div className="flex items-start gap-3"><CloudCog className="mt-0.5 size-5 text-muted" aria-hidden="true" /><div><h3 className="font-semibold">Kubernetes is optional</h3><p className="mt-1 max-w-[62ch] text-sm leading-6 text-muted">Keep deploying directly to Docker, or connect k3s when an application needs scheduling and replica management.</p></div></div><LinkButton to="/clusters?connect=true" secondary>Connect a cluster</LinkButton></div></Card>}
    </section>
    <Dialog open={!publicDemo && serverOpen} onClose={() => setServerOpen(false)} title="Connect a Docker server" description="Reference a Docker context already available to the DEEPLOi process. SSH and mutual-TLS contexts keep the daemon socket off the public network." actions={<><Button variant="secondary" onClick={() => setServerOpen(false)}>Cancel</Button><Button loading={createServer.isPending} onClick={() => createServer.mutate()}>Save and test</Button></>}>
      <div className="grid grid-cols-1 gap-4"><div className="rounded-[var(--radius-sm)] border bg-surface-inset p-4"><p className="text-xs font-semibold">One-time host preparation</p><code className="mt-2 block whitespace-pre-wrap font-mono text-[0.6875rem] text-accent">docker context create --docker host=ssh://docker-user@server deplj-edge</code><p className="mt-2 text-xs leading-5 text-muted">Run this where DEEPLOi runs, or mount a Docker config containing the context. The SSH user must be allowed to access the remote Docker socket.</p></div><Input label="Display name" value={serverForm.name} onChange={(event) => setServerForm({ ...serverForm, name: event.target.value })} /><Input label="Docker context name" value={serverForm.context_name} onChange={(event) => setServerForm({ ...serverForm, context_name: event.target.value })} /><Input label="Advertised IPv4 address" hint="Reachable from DEEPLOi and your ingress controller." value={serverForm.advertised_address} onChange={(event) => setServerForm({ ...serverForm, advertised_address: event.target.value })} /><Input label="Container bind address" hint="Use 0.0.0.0 when ingress reaches the server over its advertised address." value={serverForm.bind_address} onChange={(event) => setServerForm({ ...serverForm, bind_address: event.target.value })} />{createServer.error && <ErrorState error={createServer.error} />}</div>
    </Dialog>
  </div>
}

function DestinationGauge({ ready, total }) {
  const radius = 31
  const circumference = Math.PI * 2 * radius
  const progress = Math.min(1, ready / Math.max(1, total))
  return <svg className="size-24" viewBox="0 0 78 78" role="img" aria-label={`${ready} of ${total} deployment destinations ready`}><circle cx="39" cy="39" r={radius} fill="none" stroke="var(--surface-inset)" strokeWidth="7" /><circle className="transition-[stroke-dasharray] duration-[var(--duration-chart)] motion-reduce:transition-none" cx="39" cy="39" r={radius} fill="none" stroke="var(--accent)" strokeWidth="7" strokeLinecap="round" strokeDasharray={`${circumference * progress} ${circumference}`} transform="rotate(-90 39 39)" /><text x="39" y="37" textAnchor="middle" fill="var(--text)" fontFamily="var(--font-mono)" fontSize="15" fontWeight="600">{ready}</text><text x="39" y="51" textAnchor="middle" fill="var(--text-muted)" fontFamily="var(--font-mono)" fontSize="7">READY</text></svg>
}

function PlacementLane({ icon: Icon, label, detail, ready, optional = false }) {
  return <div className="flex items-center justify-between gap-4 p-5"><div className="flex items-center gap-3"><span className="grid size-9 place-items-center rounded-[var(--radius-sm)] bg-surface-inset"><Icon className="size-4 text-accent" aria-hidden="true" /></span><div><p className="text-sm font-semibold">{label}</p><p className="mt-1 text-xs text-muted">{detail}</p></div></div><span className="flex items-center gap-2 text-xs font-medium text-muted">{ready ? <CheckCircle2 className="size-4 text-success" aria-hidden="true" /> : <span className="size-2 rounded-full bg-border-strong" aria-hidden="true" />}{ready ? 'Ready' : optional ? 'Optional' : 'Unavailable'}</span></div>
}

function FlowStep({ icon: Icon, label, detail }) { return <div className="flex items-center gap-3"><span className="grid size-9 shrink-0 place-items-center rounded-[var(--radius-sm)] border bg-surface"><Icon className="size-4 text-accent" aria-hidden="true" /></span><div><p className="text-xs font-semibold">{label}</p><p className="mt-0.5 text-[0.6875rem] text-muted">{detail}</p></div></div> }
function FlowConnector() { return <div className="ml-[1.1rem] h-4 w-px bg-border-strong" aria-hidden="true" /> }
function Metric({ icon: Icon, value, label }) { return <div className="rounded-[var(--radius-sm)] bg-surface-inset p-3"><div className="flex items-center gap-2 text-muted"><Icon className="size-3.5" aria-hidden="true" /><span className="text-[0.6875rem]">{label}</span></div><p className="mt-2 font-mono text-xl font-semibold tabular">{value}</p></div> }
function Policy({ children }) { return <li className="flex items-center gap-2"><CheckCircle2 className="size-3.5 shrink-0 text-success" aria-hidden="true" />{children}</li> }
function Fact({ label, value }) { return <div className="min-w-0"><p className="text-[0.625rem] font-semibold uppercase tracking-[0.08em] text-muted">{label}</p><p className="mt-1 truncate font-mono text-xs font-semibold">{value}</p></div> }
function LinkButton({ to, children, secondary = false, compact = false }) { return <Link to={to} className={`${compact ? 'min-h-[var(--control-sm)] px-3 text-xs' : 'min-h-[var(--control-md)] px-4 text-sm'} inline-flex items-center justify-center gap-2 rounded-[var(--radius-sm)] border font-semibold transition-[background-color,border-color,color,transform] duration-[var(--duration-fast)] active:translate-y-px motion-reduce:transition-none ${secondary ? 'border-border-strong bg-surface-raised text-foreground hover:border-foreground/40 hover:bg-surface-muted' : 'border-accent bg-accent text-accent-ink hover:border-accent-strong hover:bg-accent-strong'}`}>{children}</Link> }

function DockerCapacityCard({ engine, history }) {
  const metrics = engine.metrics || {}
  const summary = metrics.summary || {}
  const imageStorage = (metrics.storage || []).find((item) => item.type === 'Images')?.size_bytes || 0
  return <Card className="overflow-hidden p-0"><div className="flex items-start justify-between gap-4 border-b p-5"><div className="flex min-w-0 items-start gap-3"><span className="grid size-10 shrink-0 place-items-center rounded-[var(--radius-sm)] bg-accent-soft text-accent"><Server className="size-5" /></span><div className="min-w-0"><h3 className="truncate font-semibold">{engine.name}</h3><p className="mt-1 truncate font-mono text-[0.6875rem] text-muted">{engine.context_name || 'local context'} · {engine.advertised_address}</p></div></div><Status value={engine.status} /></div>{metrics.available ? <><div className="grid grid-cols-2 gap-px bg-border sm:grid-cols-4"><CapacityFact icon={Cpu} label="Workload CPU" value={`${Number(summary.cpu_percent || 0).toFixed(1)}%`} /><CapacityFact icon={MemoryStick} label="Memory" value={formatCapacityBytes(summary.memory_used_bytes)} /><CapacityFact icon={HardDrive} label="Block writes" value={formatCapacityBytes(summary.block_write_bytes)} /><CapacityFact icon={Network} label="Network I/O" value={`${formatCompactBytes(summary.network_rx_bytes)} / ${formatCompactBytes(summary.network_tx_bytes)}`} /></div><div className="grid gap-5 p-5 md:grid-cols-[minmax(0,1.1fr)_minmax(12rem,0.9fr)]"><div><div className="flex items-center justify-between gap-3"><p className="text-xs font-semibold">CPU sample history</p><span className="font-mono text-[0.625rem] text-muted">{history.length} / 24 samples</span></div><CapacitySparkline samples={history} /><div className="mt-4 flex flex-wrap gap-x-5 gap-y-2 font-mono text-[0.6875rem] text-muted"><span>{summary.container_count || 0} containers</span><span>{summary.pids || 0} PIDs</span><span>{formatCompactBytes(imageStorage)} images</span></div></div><div><p className="text-xs font-semibold">Container pressure</p><div className="mt-3 grid gap-3">{(metrics.items || []).slice(0, 4).map((container) => <div key={container.name}><div className="flex items-center justify-between gap-3 text-[0.6875rem]"><span className="truncate font-mono font-semibold">{container.name}</span><span className="shrink-0 text-muted">{Number(container.cpu_percent || 0).toFixed(1)}% CPU · {Number(container.memory_percent || 0).toFixed(0)}% MEM</span></div><div className="mt-1.5 h-1.5 overflow-hidden rounded-full bg-surface-inset"><span className="block h-full rounded-full bg-accent transition-[width] duration-[var(--duration-chart)] motion-reduce:transition-none" style={{ width: `${Math.max(2, Math.min(100, Number(container.memory_percent || 0)))}%` }} /></div></div>)}</div></div></div></> : <div className="p-5"><p className="text-sm font-semibold">Engine metrics unavailable</p><p className="mt-2 text-xs leading-5 text-muted">{metrics.detail || 'The Docker context did not return a resource snapshot.'}</p></div>}</Card>
}

function CapacityFact({ icon: Icon, label, value }) { return <div className="bg-surface p-4"><Icon className="size-3.5 text-muted" /><p className="mt-3 font-mono text-lg font-semibold tracking-tight">{value}</p><p className="mt-1 text-[0.625rem] font-semibold uppercase tracking-[0.08em] text-muted">{label}</p></div> }

function CapacitySparkline({ samples }) {
  const values = samples.map((sample) => sample.cpu)
  const ceiling = Math.max(100, ...values)
  const points = values.length === 1 ? `4,${42 - (values[0] / ceiling) * 34} 156,${42 - (values[0] / ceiling) * 34}` : values.map((value, index) => `${4 + index * (152 / Math.max(1, values.length - 1))},${42 - (value / ceiling) * 34}`).join(' ')
  return <svg className="mt-3 h-24 w-full overflow-visible rounded-[var(--radius-sm)] bg-surface-inset" viewBox="0 0 160 48" preserveAspectRatio="none" role="img" aria-label={values.length ? `CPU history from ${values[0].toFixed(1)} to ${values.at(-1).toFixed(1)} percent` : 'Waiting for CPU history'}><defs><linearGradient id="capacity-fill" x1="0" x2="0" y1="0" y2="1"><stop offset="0" stopColor="var(--accent)" stopOpacity="0.26" /><stop offset="1" stopColor="var(--accent)" stopOpacity="0" /></linearGradient></defs><path d="M4 42H156" stroke="var(--border)" strokeWidth="0.7" strokeDasharray="3 3" />{values.length ? <><polygon points={`4,44 ${points} 156,44`} fill="url(#capacity-fill)" /><polyline points={points} fill="none" stroke="var(--accent)" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" vectorEffect="non-scaling-stroke" /></> : null}</svg>
}

function formatCapacityBytes(value) { const amount = Number(value || 0); return amount >= 1024 ** 3 ? `${(amount / 1024 ** 3).toFixed(2)} GiB` : `${(amount / 1024 ** 2).toFixed(0)} MiB` }
function formatCompactBytes(value) { const amount = Number(value || 0); if (amount >= 1_000_000_000) return `${(amount / 1_000_000_000).toFixed(1)} GB`; if (amount >= 1_000_000) return `${(amount / 1_000_000).toFixed(1)} MB`; if (amount >= 1_000) return `${(amount / 1_000).toFixed(1)} kB`; return `${amount} B` }
