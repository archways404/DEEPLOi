import { useQueries } from '@tanstack/react-query'
import { ArrowRight, Boxes, CheckCircle2, CloudCog, Container, Cpu, Network, Package, Plus, Server, ShieldCheck, Workflow } from 'lucide-react'
import { Link } from 'react-router'
import { useAuth } from '../app/providers'
import { Card, ErrorState, LoadingState, Status } from '../components/ui'
import { queries } from '../lib/api'
import { formatTime } from '../lib/utils'

export function DestinationsPage() {
  const auth = useAuth()
  const demoMode = Boolean(auth.bootstrap?.demo_mode)
  const [diagnostics, deployments, clusters] = useQueries({ queries: [
    { queryKey: ['diagnostics'], queryFn: queries.diagnostics, refetchInterval: 15_000 },
    { queryKey: ['deployments'], queryFn: queries.deployments, refetchInterval: 10_000 },
    { queryKey: ['clusters'], queryFn: queries.clusters, refetchInterval: 15_000 },
  ] })
  if ([diagnostics, deployments, clusters].some((query) => query.isLoading)) return <LoadingState label="Loading deployment destinations" />
  const failed = [diagnostics, deployments, clusters].find((query) => query.error)
  if (failed) return <ErrorState error={failed.error} retry={() => failed.refetch()} />

  const local = diagnostics.data
  const clusterItems = clusters.data.items || []
  const deploymentItems = deployments.data.items || []
  const active = deploymentItems.filter((item) => item.active || ['active', 'ready', 'verifying'].includes(item.status))
  const docker = local.dependencies.find((item) => item.name === 'docker')
  const dockerReady = demoMode || Boolean(docker?.available)
  const portCapacity = local.port_range.end - local.port_range.start + 1
  const observedServices = active.reduce((total, item) => total + (item.service_count || 0), 0)
  const readyClusters = clusterItems.filter((item) => item.status === 'connected').length
  const readyDestinations = (dockerReady ? 1 : 0) + readyClusters

  return <div className="space-y-6 signal-in">
    <header className="grid gap-5 xl:grid-cols-[minmax(0,1fr)_auto] xl:items-end">
      <div>
        <div className="mb-3 flex items-center gap-3"><span className="font-mono text-[0.6875rem] font-semibold uppercase tracking-[0.16em] text-accent">Placement control</span><span className="h-px w-10 bg-border-strong" /></div>
        <h1 className="text-4xl font-semibold tracking-[-0.045em] sm:text-5xl">Deployment destinations</h1>
        <p className="mt-3 max-w-[68ch] text-sm leading-6 text-muted">Run directly on this Docker host or place a guarded application plan on Kubernetes. The runtime is an explicit choice, not a platform-wide commitment.</p>
      </div>
      <div className="flex flex-wrap gap-2"><LinkButton to="/clusters?connect=true" secondary><Plus className="size-4" aria-hidden="true" />Connect cluster</LinkButton><LinkButton to="/applications"><Package className="size-4" aria-hidden="true" />Deploy application</LinkButton></div>
    </header>

    <section className="grid gap-4 xl:grid-cols-[minmax(0,1.35fr)_minmax(20rem,0.65fr)]" aria-labelledby="placement-overview">
      <Card className="overflow-hidden p-0" tone="raised">
        <div className="grid gap-6 p-5 sm:grid-cols-[minmax(0,1fr)_auto] sm:items-center">
          <div>
            <div className="flex flex-wrap items-center gap-2"><Status value={readyDestinations ? 'ready' : 'failed'} /><span className="font-mono text-xs text-muted">{readyDestinations} ready destination{readyDestinations === 1 ? '' : 's'}</span></div>
            <h2 id="placement-overview" className="mt-4 text-2xl font-semibold tracking-tight">Choose placement per application</h2>
            <p className="mt-2 max-w-[58ch] text-sm leading-6 text-muted">Docker keeps setup short. Kubernetes adds scheduling, replicas, and stateful workload controls when the application needs them.</p>
          </div>
          <DestinationGauge ready={readyDestinations} total={1 + clusterItems.length} />
        </div>
        <div className="grid border-t md:grid-cols-[1fr_auto_1fr] md:items-stretch">
          <PlacementLane icon={Container} label="Direct Docker" detail={`${active.length} active deployments`} ready={dockerReady} />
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

    <section aria-labelledby="local-docker-heading">
      <div className="mb-3 flex flex-wrap items-end justify-between gap-3"><div><p className="font-mono text-[0.6875rem] font-semibold uppercase tracking-[0.14em] text-muted">Standalone runtime</p><h2 id="local-docker-heading" className="mt-2 text-2xl font-semibold tracking-tight">This DEPLj host</h2></div><span className="font-mono text-xs text-muted">{local.host_address}</span></div>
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
      {clusterItems.length ? <div className="grid gap-3 lg:grid-cols-2">{clusterItems.map((cluster) => <Link key={cluster.id} to="/clusters" className="group rounded-[var(--radius-lg)] border bg-surface p-5 transition-[background-color,border-color,transform] duration-[var(--duration-fast)] hover:-translate-y-0.5 hover:border-accent/60 hover:bg-surface-raised motion-reduce:transform-none"><div className="flex items-start justify-between gap-4"><span className="grid size-10 place-items-center rounded-[var(--radius-sm)] bg-info-soft text-info"><CloudCog className="size-5" aria-hidden="true" /></span><Status value={cluster.status} /></div><h3 className="mt-5 text-lg font-semibold group-hover:text-accent-strong">{cluster.name}</h3><p className="mt-2 break-all font-mono text-xs text-muted">{cluster.server_url || 'Endpoint stored in kubeconfig'}</p><div className="mt-5 grid grid-cols-3 gap-3 border-t pt-4"><Fact label="Provider" value={cluster.provider} /><Fact label="Nodes" value={cluster.node_count ?? 0} /><Fact label="Checked" value={cluster.last_checked_at ? formatTime(cluster.last_checked_at) : 'Never'} /></div></Link>)}</div> : <Card tone="inset"><div className="flex flex-wrap items-center justify-between gap-5"><div className="flex items-start gap-3"><CloudCog className="mt-0.5 size-5 text-muted" aria-hidden="true" /><div><h3 className="font-semibold">Kubernetes is optional</h3><p className="mt-1 max-w-[62ch] text-sm leading-6 text-muted">Keep deploying directly to Docker, or connect k3s when an application needs scheduling and replica management.</p></div></div><LinkButton to="/clusters?connect=true" secondary>Connect a cluster</LinkButton></div></Card>}
    </section>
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
