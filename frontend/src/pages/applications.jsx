import { useMemo, useState } from 'react'
import { useQueries, useQuery } from '@tanstack/react-query'
import { Activity, AlertTriangle, ArrowRight, Box, Boxes, CloudCog, Container, FileCode2, GitBranch, Layers3, Network, Package, Plus, Radio, Route, Search, Server, Workflow } from 'lucide-react'
import { Link, useSearchParams } from 'react-router'
import { queries } from '../lib/api'
import { useAuth } from '../app/providers'
import { buildApplicationInventory, filterApplications, summarizeApplications } from '../lib/applications-model'
import { Button, Card, Dialog, EmptyState, ErrorState, Input, LoadingState, SelectField, Status } from '../components/ui'
import { ComposeStackReview } from '../components/compose-stack-review'
import { cn, formatTime, titleCase } from '../lib/utils'

const runtimeOptions = [
  { value: 'all', label: 'All runtimes', detail: 'Docker and Kubernetes together' },
  { value: 'docker', label: 'Docker and Compose', detail: 'This host and connected servers' },
  { value: 'kubernetes', label: 'Kubernetes', detail: 'k3s and conformant clusters' },
]

export function ApplicationsPage() {
  const { bootstrap, user } = useAuth()
  const publicDemo = Boolean(bootstrap?.public_demo)
  const [searchParams, setSearchParams] = useSearchParams()
  const search = searchParams.get('q') || ''
  const requestedRuntime = searchParams.get('runtime')
  const runtime = runtimeOptions.some(({ value }) => value === requestedRuntime) ? requestedRuntime : 'all'
  const selectedId = searchParams.get('application')
  const [reviewStack, setReviewStack] = useState(false)
  const [deployRequested, setDeployRequested] = useState(false)
  const deployOpen = !publicDemo && (deployRequested || searchParams.get('deploy') === 'true')
  function updateView(key, value, { replace = false } = {}) {
    const next = new URLSearchParams(searchParams)
    if (value) next.set(key, value)
    else next.delete(key)
    setSearchParams(next, { replace, preventScrollReset: true })
  }

  function closeDeploy() {
    setDeployRequested(false)
    if (searchParams.has('deploy')) updateView('deploy', '', { replace: true })
  }
  const projects = useQuery({ queryKey: ['projects'], queryFn: queries.projects })
  const deployments = useQuery({ queryKey: ['deployments'], queryFn: queries.deployments, refetchInterval: 10_000 })
  const routes = useQuery({ queryKey: ['routes'], queryFn: queries.routes })
  const clusters = useQuery({ queryKey: ['clusters'], queryFn: queries.clusters })
  const traffic = useQuery({ queryKey: ['traffic'], queryFn: queries.traffic, refetchInterval: 5_000 })
  const clusterItems = useMemo(() => clusters.data?.items || [], [clusters.data])
  const clusterApplicationQueries = useQueries({
    queries: clusterItems.map((cluster) => ({
      queryKey: ['cluster-applications', cluster.id],
      queryFn: () => queries.clusterApplications(cluster.id),
      refetchInterval: 10_000,
    })),
  })
  const clusterApplications = clusterApplicationQueries.flatMap((query, index) =>
    (query.data?.items || []).map((application) => ({ application, cluster: clusterItems[index] })),
  )
  const observableClusters = clusterItems.filter((cluster) => cluster.status === 'connected')
  const clusterOverviewQueries = useQueries({
    queries: observableClusters.map((cluster) => ({
      queryKey: ['cluster-overview', cluster.id, 'all'],
      queryFn: () => queries.clusterOverview(cluster.id, 'all'),
      refetchInterval: 10_000,
      retry: false,
    })),
  })
  const discoveredWorkloads = clusterOverviewQueries.flatMap((query, index) =>
    (query.data?.workloads || []).map((workload) => ({ workload, cluster: observableClusters[index], observedAt: query.data.observed_at })),
  )
  const unavailableInventories = clusterOverviewQueries.filter((query) => query.error).length
  const inventory = useMemo(() => buildApplicationInventory({
    projects: projects.data?.items,
    deployments: deployments.data?.items,
    routes: routes.data?.items,
    clusters: clusterItems,
    clusterApplications,
    discoveredWorkloads,
  }), [projects.data, deployments.data, routes.data, clusterItems, clusterApplications, discoveredWorkloads])
  const filtered = useMemo(() => filterApplications(inventory, search, runtime), [inventory, search, runtime])
  const summary = useMemo(() => summarizeApplications(inventory), [inventory])
  const selected = filtered.find((item) => item.id === selectedId) || filtered[0]

  const primaryQueries = [projects, deployments, routes, clusters, traffic]
  if (primaryQueries.some((query) => query.isLoading)) return <LoadingState label="Loading applications" />
  const error = primaryQueries.find((query) => query.error)?.error || clusterApplicationQueries.find((query) => query.error)?.error
  if (error) return <ErrorState error={error} />

  return <div className="space-y-7 signal-in">
    <header className="grid gap-6 xl:grid-cols-[minmax(0,1fr)_auto] xl:items-end">
      <h1 className="text-4xl font-semibold tracking-tight">Applications</h1>
      <div className="flex flex-wrap gap-2"><Link to="/projects" className="inline-flex min-h-[var(--control-md)] items-center gap-2 rounded-[var(--radius-sm)] border border-border-strong bg-surface-raised px-4 text-sm font-semibold hover:bg-surface-muted"><GitBranch className="size-4" aria-hidden="true" />Projects</Link>{!publicDemo && user?.role === 'owner' && <Button variant="secondary" onClick={() => setReviewStack(true)}>Review Portainer stack</Button>}{publicDemo ? <Link to="/dashboard" className="inline-flex min-h-[var(--control-md)] items-center rounded-[var(--radius-sm)] bg-accent px-4 text-sm font-semibold text-accent-ink hover:bg-accent-strong">Open release simulator</Link> : <Button onClick={() => setDeployRequested(true)}><Plus className="size-4" aria-hidden="true" />Deploy application</Button>}</div>
    </header>

    {unavailableInventories > 0 && <div className="flex items-start gap-3 rounded-[var(--radius-md)] border border-warning/40 bg-warning-soft p-4 text-warning" role="status"><AlertTriangle className="mt-0.5 size-4 shrink-0" aria-hidden="true" /><div><p className="text-sm font-semibold">Some Kubernetes inventory is temporarily unavailable</p><p className="mt-1 text-xs leading-5">{unavailableInventories} connected cluster{unavailableInventories === 1 ? '' : 's'} could not be observed. Docker applications and available clusters remain usable.</p></div><Link to="/clusters" className="ml-auto shrink-0 text-xs font-semibold underline-offset-4 hover:underline">Review clusters</Link></div>}

    <section className="grid gap-4 xl:grid-cols-[minmax(0,1.55fr)_minmax(18rem,0.45fr)]">
      <Card tone="raised" className="overflow-hidden p-0">
        <div className="grid gap-0 lg:grid-cols-[minmax(18rem,0.78fr)_minmax(0,1.22fr)]">
          <div className="border-b p-5 lg:border-b-0 lg:border-r sm:p-6">
            <div className="flex items-start justify-between gap-4"><div><p className="font-mono text-[0.6875rem] font-semibold uppercase tracking-[0.12em] text-muted">Runtime portfolio</p><p className="mt-2 text-3xl font-semibold tracking-[-0.04em]">{summary.healthy}/{summary.total}</p><p className="mt-1 text-xs text-muted">applications reporting healthy state</p></div><RuntimeRing docker={summary.docker} kubernetes={summary.kubernetes} total={summary.total} /></div>
            <div className="mt-6 grid grid-cols-2 gap-3"><RuntimeStat icon={Container} value={summary.docker} label="Docker" /><RuntimeStat icon={CloudCog} value={summary.kubernetes} label="Kubernetes" /><RuntimeStat icon={Route} value={summary.routes} label="Routes" /><RuntimeStat icon={Layers3} value={summary.services} label="Components" /></div>
            {summary.attention > 0 && <div className="mt-4 flex items-center gap-2 rounded-[var(--radius-sm)] border border-warning/40 bg-warning-soft px-3 py-2 text-xs text-warning"><Activity className="size-4 shrink-0" aria-hidden="true" /><span>{summary.attention} application{summary.attention === 1 ? '' : 's'} need operator attention.</span></div>}
          </div>
          <div className="p-5 sm:p-6">
            <div className="flex flex-wrap items-start justify-between gap-3"><div><p className="font-mono text-[0.6875rem] font-semibold uppercase tracking-[0.12em] text-muted">Selected application</p><h2 className="mt-2 text-2xl font-semibold tracking-tight">{selected?.name || 'Nothing selected'}</h2></div>{selected && <Status value={selected.status} />}</div>
            {selected ? <><ApplicationFlow application={selected} /><div className="mt-5 grid gap-3 sm:grid-cols-3"><Detail label="Environment" value={selected.environment} /><Detail label="Runtime target" value={selected.runtimeName} /><Detail label="Last observed" value={selected.updatedAt ? formatTime(selected.updatedAt) : 'Not deployed'} /></div><div className="mt-5 flex flex-wrap items-center justify-between gap-3 border-t pt-4"><p className="max-w-[48ch] text-xs leading-5 text-muted">{selected.description}</p><Link to={selected.href} className="inline-flex min-h-9 items-center gap-2 rounded-[var(--radius-sm)] border border-border-strong bg-surface-raised px-3 text-xs font-semibold hover:bg-surface-muted">Open application <ArrowRight className="size-3.5" aria-hidden="true" /></Link></div></> : <EmptyState icon={Box} title="No application matches" description="Clear the search or choose another runtime." />}
          </div>
        </div>
      </Card>
      <Card className="overflow-hidden p-0">
        <div className="flex items-center justify-between border-b px-5 py-4"><div><div className="flex items-center gap-2"><Radio className="size-4 text-success" aria-hidden="true" /><h2 className="font-semibold">Request latency</h2></div><p className="mt-1 text-xs text-muted">Control-plane requests, latest first</p></div><span className="font-mono text-xs text-muted">{traffic.data?.in_flight || 0} live</span></div>
        <LatencyGraph events={traffic.data?.recent || []} />
        <div className="grid grid-cols-2 border-t"><MetricCell label="Observed" value={traffic.data?.total_requests || 0} /><MetricCell label="Routes" value={summary.routes} divider /></div>
      </Card>
    </section>

    <section className="grid items-start gap-4 xl:grid-cols-[minmax(18rem,0.62fr)_minmax(0,1.38fr)]">
      <Card className="p-4">
        <div className="grid gap-3 sm:grid-cols-[minmax(0,1fr)_13rem] xl:grid-cols-1"><Input label="Search applications" hideLabel value={search} onChange={(event) => updateView('q', event.target.value, { replace: true })} placeholder="Search name, source, namespace" /><SelectField label="Runtime" value={runtime} onChange={(value) => updateView('runtime', value === 'all' ? '' : value)} options={runtimeOptions} /></div>
        <div className="scroll-cue mt-4 max-h-[34rem] space-y-2 overflow-y-auto pr-1" aria-label="Applications">
          {filtered.map((application) => <button key={application.id} type="button" aria-pressed={application.id === selected?.id} onClick={() => { if (selectedId !== application.id) updateView('application', application.id) }} className={cn('group w-full rounded-[var(--radius-md)] border p-4 text-left transition-[background-color,border-color,transform] duration-[var(--duration-fast)] hover:-translate-y-px hover:border-border-strong hover:bg-surface-raised motion-reduce:transform-none', application.id === selected?.id && 'border-accent/60 bg-accent-soft')}><div className="flex items-start gap-3"><span className={cn('mt-0.5 grid size-9 shrink-0 place-items-center rounded-[var(--radius-sm)]', application.runtime === 'kubernetes' ? 'bg-info-soft text-info' : 'bg-surface-muted text-muted')}>{application.runtime === 'kubernetes' ? <CloudCog className="size-4" aria-hidden="true" /> : <Container className="size-4" aria-hidden="true" />}</span><span className="min-w-0 flex-1"><span className="flex items-center justify-between gap-3"><span className="truncate text-sm font-semibold">{application.name}</span><Status value={application.status} className="scale-90" /></span><span className="mt-1 block truncate font-mono text-[0.6875rem] text-muted">{application.source}</span><span className="mt-3 flex items-center justify-between gap-3 text-[0.6875rem] text-muted"><span>{titleCase(application.runtime)} · {application.environment}</span><span>{application.serviceCount} component{application.serviceCount === 1 ? '' : 's'}</span></span></span></div></button>)}
          {!filtered.length && <div className="p-2"><EmptyState icon={Search} title="No matching applications" description="Try a shorter search or include both runtimes." /></div>}
        </div>
      </Card>

      <Card className="overflow-hidden p-0">
        <div className="flex flex-wrap items-start justify-between gap-4 border-b px-5 py-4"><h2 className="text-lg font-semibold">Routes and deployment</h2><Link to="/observability" className="inline-flex min-h-9 items-center gap-2 rounded-[var(--radius-sm)] border border-border-strong bg-surface-raised px-3 text-xs font-semibold hover:bg-surface-muted">Open live operations <ArrowRight className="size-3.5" aria-hidden="true" /></Link></div>
        {selected ? <div className="grid gap-0 lg:grid-cols-[minmax(0,1.2fr)_minmax(16rem,0.8fr)]"><div className="p-5"><h3 className="text-sm font-semibold">Traffic destinations</h3><p className="mt-1 text-xs text-muted">Public routes remain attached to the application when the runtime changes.</p><div className="mt-4 grid gap-2">{selected.routes.length ? selected.routes.map((route) => <div key={route.id} className="flex flex-wrap items-center justify-between gap-3 rounded-[var(--radius-sm)] border bg-surface-raised px-3 py-3"><div className="flex min-w-0 items-center gap-3"><Network className="size-4 shrink-0 text-accent" aria-hidden="true" /><div className="min-w-0"><p className="truncate font-mono text-xs font-semibold">{route.domain}{route.path}</p><p className="mt-1 text-[0.6875rem] text-muted">{route.protection_mode === 'voidauth' ? 'Identity protected' : 'Public'} · {route.tls_mode} TLS</p></div></div><Status value={route.status} /></div>) : <div className="rounded-[var(--radius-sm)] border border-dashed p-4 text-xs leading-5 text-muted">No public route is attached. The runtime remains private until a route is configured.</div>}</div></div><div className="border-t bg-surface-inset p-5 lg:border-l lg:border-t-0"><h3 className="text-sm font-semibold">Deployment facts</h3><div className="mt-4 grid gap-3"><Fact label="Source type" value={titleCase(selected.sourceKind)} /><Fact label="Runtime" value={selected.runtime === 'kubernetes' ? 'Kubernetes' : 'Docker / Compose'} /><Fact label="Components" value={selected.serviceCount} /><Fact label="Public routes" value={selected.routeCount} /></div><Link to={selected.runtime === 'kubernetes' ? selected.href : '/deployments'} className="mt-5 inline-flex min-h-6 items-center gap-2 text-xs font-semibold text-accent-strong hover:underline">{selected.runtime === 'kubernetes' ? 'Inspect cluster topology' : 'Inspect deployments'} <ArrowRight className="size-3.5" aria-hidden="true" /></Link></div></div> : null}
      </Card>
    </section>

    {reviewStack && <ComposeStackReview onClose={() => setReviewStack(false)} />}
    <DeployApplicationDialog open={deployOpen} onClose={closeDeploy} />
  </div>
}

function DeployApplicationDialog({ open, onClose }) {
  const paths = [
    { title: 'Git repository on Kubernetes', detail: 'Choose a branch and namespace, then review deplj.yaml before applying.', icon: GitBranch, href: '/projects/import?strategy=kubernetes', runtime: 'Kubernetes' },
    { title: 'Image on Kubernetes', detail: 'Start a single instance on a connected cluster and review the generated resources before applying.', icon: CloudCog, href: '/clusters?plan=image', runtime: 'Kubernetes' },
    { title: 'Container image', detail: 'Pull and verify an immutable OCI image without rebuilding it.', icon: Package, href: '/projects/import?strategy=image', runtime: 'Docker' },
    { title: 'Git repository', detail: 'Build a Dockerfile or generate an auditable container from source.', icon: GitBranch, href: '/projects/import?strategy=dockerfile', runtime: 'Docker' },
    { title: 'Docker Compose', detail: 'Parse a multi-service Compose model and choose which services receive traffic.', icon: Boxes, href: '/projects/import?strategy=compose', runtime: 'Docker' },
    { title: 'DEEPLOi manifest', detail: 'Plan stateless and stateful workloads, review generated Kubernetes YAML, then apply.', icon: FileCode2, href: '/clusters?plan=true', runtime: 'Kubernetes' },
    { title: 'Connect a cluster', detail: 'Add k3s or an existing conformant cluster before placing applications on it.', icon: CloudCog, href: '/clusters?connect=true', runtime: 'Infrastructure' },
  ]
  return <Dialog open={open} onClose={onClose} title="Deploy an application" description="Choose a source and runtime." size="lg"><div className="grid gap-3 sm:grid-cols-2">{paths.map(({ title, detail, icon: Icon, href, runtime }) => <Link key={title} to={href} onClick={onClose} className="group rounded-[var(--radius-md)] border bg-surface p-5 transition-[background-color,border-color,transform] duration-[var(--duration-fast)] hover:-translate-y-0.5 hover:border-accent/60 hover:bg-surface-raised motion-reduce:transform-none"><div className="flex items-start justify-between gap-4"><span className="grid size-10 place-items-center rounded-[var(--radius-sm)] bg-accent-soft text-accent"><Icon className="size-5" aria-hidden="true" /></span><span className="font-mono text-[0.625rem] font-semibold uppercase tracking-[0.1em] text-muted">{runtime}</span></div><h3 className="mt-5 font-semibold group-hover:text-accent-strong">{title}</h3><p className="mt-2 text-xs leading-5 text-muted">{detail}</p><span className="mt-5 inline-flex items-center gap-2 text-xs font-semibold">Continue <ArrowRight className="size-3.5 transition-transform group-hover:translate-x-0.5 motion-reduce:transform-none" aria-hidden="true" /></span></Link>)}</div><div className="mt-4 flex items-start gap-3 rounded-[var(--radius-sm)] border bg-surface-inset p-4"><Server className="mt-0.5 size-4 shrink-0 text-muted" aria-hidden="true" /><p className="text-xs leading-5 text-muted"><span className="font-semibold text-foreground">A cluster is optional.</span> Docker and Compose can run on this host or on a connected Docker server.</p></div></Dialog>
}

function ApplicationFlow({ application }) {
  const RuntimeIcon = application.runtime === 'kubernetes' ? CloudCog : Container
  return <div className="mt-6 rounded-[var(--radius-md)] border bg-surface-inset p-4"><div className="grid grid-cols-[minmax(0,1fr)_1rem_minmax(0,1fr)_1rem_minmax(0,1fr)_1rem_minmax(0,1fr)] items-center gap-1.5" role="img" aria-label={`${application.name} flows from source through ${application.runtime} to ${application.routeCount} routes`}><FlowNode icon={GitBranch} label={titleCase(application.sourceKind)} detail="Source" /><FlowLink /><FlowNode icon={Workflow} label="Release" detail={application.environment} /><FlowLink active /><FlowNode icon={RuntimeIcon} label={application.runtime === 'kubernetes' ? 'K8s' : 'Docker'} detail={`${application.serviceCount} components`} /><FlowLink /><FlowNode icon={Network} label={`${application.routeCount} routes`} detail="Traffic" /></div></div>
}

function FlowNode({ icon: Icon, label, detail }) { return <div className="min-w-0 flex-1"><span className="grid size-8 place-items-center rounded-[var(--radius-sm)] bg-surface-raised text-muted"><Icon className="size-4" aria-hidden="true" /></span><p className="mt-2 truncate text-xs font-semibold">{label}</p><p className="mt-0.5 truncate font-mono text-[0.625rem] text-muted">{detail}</p></div> }
function FlowLink({ active = false }) { return <span className="relative h-px w-full overflow-hidden bg-border-strong" aria-hidden="true"><span className={cn('flow-signal absolute inset-y-0 w-8 bg-accent opacity-0', active && 'opacity-100')} /></span> }

function RuntimeRing({ docker, kubernetes, total }) {
  const size = 74
  const radius = 27
  const circumference = 2 * Math.PI * radius
  const dockerShare = total ? docker / total : 0
  const k8sShare = total ? kubernetes / total : 0
  return <svg width={size} height={size} viewBox="0 0 74 74" role="img" aria-label={`${docker} Docker and ${kubernetes} Kubernetes applications`}><circle cx="37" cy="37" r={radius} fill="none" stroke="var(--surface-inset)" strokeWidth="8" /><circle cx="37" cy="37" r={radius} fill="none" stroke="var(--accent)" strokeWidth="8" strokeLinecap="round" strokeDasharray={`${circumference * dockerShare} ${circumference}`} transform="rotate(-90 37 37)" /><circle cx="37" cy="37" r={radius} fill="none" stroke="var(--info)" strokeWidth="8" strokeLinecap="round" strokeDasharray={`${circumference * k8sShare} ${circumference}`} strokeDashoffset={-circumference * dockerShare} transform="rotate(-90 37 37)" /><text x="37" y="41" textAnchor="middle" fill="var(--text)" fontFamily="var(--font-mono)" fontSize="13" fontWeight="600">{total}</text></svg>
}

function LatencyGraph({ events }) {
  const samples = events.slice(0, 18).reverse().map((event) => Number(event.duration_ms || 0)).filter(Number.isFinite)
  if (samples.length < 2) return <div className="grid min-h-48 place-items-center px-5 text-center text-xs leading-5 text-muted">Latency appears after at least two requests reach the control plane.</div>
  const max = Math.max(...samples, 1)
  const points = samples.map((value, index) => `${(index / (samples.length - 1)) * 280},${92 - (value / max) * 72}`).join(' ')
  const latest = samples[samples.length - 1]
  const average = samples.reduce((total, value) => total + value, 0) / samples.length
  return <div className="p-5"><div className="mb-3 flex items-end justify-between gap-4"><div><p className="font-mono text-2xl font-semibold tracking-[-0.04em]">{latest.toFixed(1)} ms</p><p className="mt-1 text-[0.6875rem] text-muted">latest request</p></div><p className="font-mono text-[0.6875rem] text-muted">avg {average.toFixed(1)} ms</p></div><svg viewBox="0 0 280 104" className="h-36 w-full" preserveAspectRatio="none" role="img" aria-label={`Request latency chart. Latest ${latest.toFixed(1)} milliseconds, average ${average.toFixed(1)} milliseconds.`}><title>Request latency</title><line x1="0" y1="92" x2="280" y2="92" stroke="var(--border)" strokeWidth="1" /><line x1="0" y1="56" x2="280" y2="56" stroke="var(--grid-line)" strokeWidth="1" /><polyline className="chart-line" fill="none" stroke="var(--accent)" strokeWidth="2.5" vectorEffect="non-scaling-stroke" points={points} /></svg></div>
}

function RuntimeStat({ icon: Icon, value, label }) { return <div className="rounded-[var(--radius-sm)] border bg-surface-inset px-3 py-3"><div className="flex items-center justify-between gap-2"><Icon className="size-3.5 text-muted" aria-hidden="true" /><span className="font-mono text-lg font-semibold">{value}</span></div><p className="mt-2 text-[0.6875rem] text-muted">{label}</p></div> }
function Detail({ label, value }) { return <div><p className="font-mono text-[0.625rem] uppercase tracking-[0.1em] text-muted">{label}</p><p className="mt-1 truncate text-xs font-semibold">{value}</p></div> }
function Fact({ label, value }) { return <div className="flex items-center justify-between gap-4 border-t pt-3 text-xs"><span className="text-muted">{label}</span><span className="font-mono font-semibold">{value}</span></div> }
function MetricCell({ label, value, divider = false }) { return <div className={cn('px-5 py-4', divider && 'border-l')}><p className="font-mono text-lg font-semibold">{value}</p><p className="mt-1 text-[0.6875rem] text-muted">{label}</p></div> }
