import { useMemo, useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import {
  AlertTriangle,
  Box,
  Boxes,
  ChevronRight,
  CircleDot,
  Container,
  Cpu,
  GitBranch,
  GitFork,
  Globe2,
  Image,
  KeyRound,
  List,
  PackageCheck,
  RefreshCw,
  Search,
  ServerCog,
  TerminalSquare,
  Workflow,
  X,
} from 'lucide-react'
import { queries } from '../lib/api'
import { buildProjectXrayLayout } from '../lib/project-xray-layout'
import { cn, formatTime, titleCase } from '../lib/utils'
import { LiveTerminal } from './live-terminal'
import { Button, Card, Dialog, EmptyState, ErrorState, Input, LoadingState, Status } from './ui'

const KIND_ICONS = {
  Repository: GitBranch,
  Project: Box,
  Environment: GitFork,
  Release: PackageCheck,
  Image,
  Deployment: Container,
  'Kubernetes application': Boxes,
  Service: ServerCog,
  Route: Globe2,
  'Secret binding': KeyRound,
  Job: Workflow,
}

const ATTENTION = new Set(['failed', 'error', 'critical', 'unhealthy', 'warning', 'drifted', 'manual_action_required', 'canceled'])

export function ProjectXray({ project }) {
  const query = useQuery({
    queryKey: ['project-xray', project.id],
    queryFn: () => queries.projectXray(project.id),
    refetchInterval: 15_000,
  })
  const [search, setSearch] = useState('')
  const [kind, setKind] = useState('all')
  const [view, setView] = useState('graph')
  const [selectedId, setSelectedId] = useState(null)

  const nodes = useMemo(() => query.data?.nodes || [], [query.data?.nodes])
  const kinds = useMemo(() => [...new Set(nodes.map((node) => node.kind))].sort(), [nodes])
  const filteredNodes = useMemo(() => {
    const needle = search.trim().toLowerCase()
    return nodes.filter((node) => (kind === 'all' || node.kind === kind) && (!needle || `${node.kind} ${node.name} ${node.detail} ${node.owner}`.toLowerCase().includes(needle)))
  }, [nodes, kind, search])
  const visibleIds = useMemo(() => new Set(filteredNodes.map((node) => node.id)), [filteredNodes])
  const edges = useMemo(() => (query.data?.edges || []).filter((edge) => visibleIds.has(edge.source) && visibleIds.has(edge.target)), [query.data?.edges, visibleIds])
  const selected = filteredNodes.find((node) => node.id === selectedId) || null

  if (query.isLoading) return <LoadingState label="Mapping project ownership" />
  if (query.error) return <ErrorState error={query.error} retry={query.refetch} />

  const summary = query.data.summary
  return <div className="space-y-5 signal-in">
    <header className="grid gap-4 xl:grid-cols-[minmax(0,1fr)_auto] xl:items-end">
      <div>
        <div className="mb-3 flex items-center gap-3"><span className="font-mono text-[0.6875rem] font-semibold uppercase tracking-[0.16em] text-accent">Project X-ray</span><span className="h-px w-10 bg-border-strong" /></div>
        <h2 className="text-2xl font-semibold tracking-[-0.025em] sm:text-3xl">One application, every moving part.</h2>
        <p className="mt-2 max-w-[72ch] text-sm leading-6 text-muted">Follow this project from source to release, runtime, public route, and injected dependencies. Select any resource to inspect ownership and observed state.</p>
      </div>
      <div className="flex flex-wrap items-center gap-2">
        <span className="flex min-h-9 items-center gap-2 rounded-[var(--radius-sm)] border bg-surface px-3 font-mono text-[0.6875rem] text-muted"><span className={cn('size-2 rounded-full', summary.health === 'healthy' ? 'bg-success' : 'bg-warning')} aria-hidden="true" />Observed {formatTime(query.data.observed_at)}</span>
        <Button variant="secondary" size="sm" loading={query.isFetching} onClick={() => query.refetch()}><RefreshCw className="size-3.5" aria-hidden="true" />Refresh</Button>
      </div>
    </header>

    <Card tone="raised" className="grid grid-cols-2 gap-4 p-4 xl:grid-cols-[1.2fr_repeat(4,minmax(7rem,0.55fr))] xl:items-center">
      <div className="col-span-2 flex items-center gap-3 xl:col-span-1"><span className={cn('grid size-10 place-items-center rounded-[var(--radius-sm)]', summary.health === 'healthy' ? 'bg-success-soft text-success' : 'bg-warning-soft text-warning')}>{summary.health === 'healthy' ? <CircleDot className="size-5" aria-hidden="true" /> : <AlertTriangle className="size-5" aria-hidden="true" />}</span><div><p className="text-sm font-semibold">{summary.health === 'healthy' ? 'All observed paths healthy' : `${summary.attention_resources} resources need attention`}</p><p className="mt-1 text-xs text-muted">{summary.healthy_resources} healthy resources</p></div></div>
      <SummaryValue label="Environments" value={summary.environments} />
      <SummaryValue label="Active runtimes" value={summary.active_deployments} />
      <SummaryValue label="Services" value={summary.services} />
      <SummaryValue label="Public routes" value={summary.routes} />
    </Card>

    <Card className="overflow-hidden p-0">
      <div className="grid border-b xl:grid-cols-[minmax(15rem,0.7fr)_minmax(0,1fr)_auto] xl:items-end">
        <div className="border-b p-4 xl:border-b-0 xl:border-r"><p className="font-mono text-[0.625rem] font-semibold uppercase tracking-[0.12em] text-muted">Ownership map</p><p className="mt-1 text-sm font-semibold">{filteredNodes.length} of {nodes.length} resources</p></div>
        <div className="border-b p-3 xl:border-b-0"><Input label="Search project resources" hideLabel value={search} onChange={(event) => setSearch(event.target.value)} placeholder="Search resources, owners, or state…" /></div>
        <div className="flex items-center gap-1 p-3" role="group" aria-label="Project map view">
          <Button variant={view === 'graph' ? 'secondary' : 'ghost'} size="sm" aria-pressed={view === 'graph'} onClick={() => setView('graph')}><GitFork className="size-3.5" aria-hidden="true" />Graph</Button>
          <Button variant={view === 'list' ? 'secondary' : 'ghost'} size="sm" aria-pressed={view === 'list'} onClick={() => setView('list')}><List className="size-3.5" aria-hidden="true" />List</Button>
        </div>
      </div>
      <div className="grid min-h-[34rem] xl:grid-cols-[15rem_minmax(0,1fr)]">
        <aside className="border-b bg-surface-inset/60 p-3 xl:border-b-0 xl:border-r" aria-label="Project resource filters">
          <p className="mb-3 px-2 font-mono text-[0.625rem] font-semibold uppercase tracking-[0.12em] text-muted">Resource types</p>
          <div className="scroll-cue flex gap-1 overflow-x-auto pb-2 xl:grid xl:overflow-visible xl:pb-0"><Filter active={kind === 'all'} label="Show all" count={nodes.length} icon={Boxes} onClick={() => setKind('all')} />{kinds.map((item) => <Filter key={item} active={kind === item} label={item} count={nodes.filter((node) => node.kind === item).length} icon={KIND_ICONS[item] || Box} onClick={() => setKind(item)} />)}</div>
          <div className="mt-5 hidden border-t pt-4 xl:block"><p className="px-2 font-mono text-[0.625rem] font-semibold uppercase tracking-[0.12em] text-muted">How to read it</p><p className="mt-2 px-2 text-xs leading-5 text-muted">Arrows show ownership and delivery flow. Select a node to isolate its direct connections.</p></div>
        </aside>
        <section className="min-w-0" aria-label="Project ownership map">
          {!filteredNodes.length ? <EmptyState icon={Search} title="No resources match" description="Clear the search or show every resource type." action={<Button variant="secondary" onClick={() => { setSearch(''); setKind('all') }}>Clear filters</Button>} /> : view === 'list' ? <XrayList nodes={filteredNodes} onSelect={(node) => setSelectedId(node.id)} /> : <XrayGraph nodes={filteredNodes} edges={edges} selected={selected} onSelect={(node) => setSelectedId(node.id)} />}
        </section>
      </div>
      {selected && <XrayInspector node={selected} edges={edges.filter((edge) => edge.source === selected.id || edge.target === selected.id)} nodes={filteredNodes} onSelect={(node) => setSelectedId(node.id)} onClose={() => setSelectedId(null)} />}
    </Card>

    <ProjectKubernetesRuntime projectId={project.id} />

    <div className="grid gap-5 xl:grid-cols-[0.82fr_1.18fr]">
      <AttentionPanel issues={query.data.issues} />
      <Timeline events={query.data.timeline} onSelect={(id) => { if (visibleIds.has(id)) setSelectedId(id) }} />
    </div>
  </div>
}

function ProjectKubernetesRuntime({ projectId }) {
  const query = useQuery({ queryKey: ['project-kubernetes', projectId], queryFn: () => queries.projectKubernetes(projectId), refetchInterval: 10_000 })
  const [selectedPod, setSelectedPod] = useState(null)
  const podLogs = useQuery({
    queryKey: ['project-kubernetes-pod-logs', selectedPod?.clusterId, selectedPod?.namespace, selectedPod?.name],
    queryFn: () => queries.clusterPodLogs(selectedPod.clusterId, selectedPod.namespace, selectedPod.name, 500),
    enabled: Boolean(selectedPod),
  })

  if (query.isLoading) return <LoadingState label="Reading project Kubernetes runtime" />
  if (query.error) return <Card id="kubernetes-runtime"><ErrorState error={query.error} retry={query.refetch} /></Card>
  const items = query.data?.items || []
  if (!items.length) return null
  const pods = items.reduce((total, item) => total + (item.runtime?.pods?.length || 0), 0)
  const healthyPods = items.reduce((total, item) => total + (item.runtime?.pods?.filter((pod) => pod.ready).length || 0), 0)
  const workloads = items.reduce((total, item) => total + (item.runtime?.workloads?.length || 0), 0)

  return <section id="kubernetes-runtime" className="scroll-mt-24" aria-labelledby="project-kubernetes-title">
    <Card className="overflow-hidden p-0">
      <div className="grid gap-4 border-b px-5 py-4 xl:grid-cols-[minmax(0,1fr)_auto] xl:items-end">
        <div><div className="flex items-center gap-2"><Boxes className="size-4 text-accent" aria-hidden="true" /><h2 id="project-kubernetes-title" className="font-semibold">Project Kubernetes</h2><span className="rounded-full bg-info-soft px-2 py-1 font-mono text-[0.625rem] font-semibold text-info">LIVE</span></div><p className="mt-1 max-w-[75ch] text-xs leading-5 text-muted">Only this project’s assigned namespaces are shown. Inspect replica placement and bounded pod output without leaving the project.</p></div>
        <div className="flex flex-wrap items-center gap-2"><span className="font-mono text-[0.6875rem] text-muted">{healthyPods}/{pods} pods ready · {workloads} workloads</span><Button variant="secondary" size="sm" loading={query.isFetching} onClick={() => query.refetch()}><RefreshCw className="size-3.5" aria-hidden="true" />Refresh</Button></div>
      </div>
      <div className="divide-y">{items.map((item) => <ProjectKubernetesEnvironment key={item.environment.id} item={item} onInspect={(pod) => setSelectedPod({ ...pod, clusterId: item.cluster.id, clusterName: item.cluster.name, environmentName: item.environment.name, namespace: item.namespace })} />)}</div>
    </Card>
    <Dialog open={Boolean(selectedPod)} onClose={() => setSelectedPod(null)} title="Inspect project pod" description={selectedPod ? `${selectedPod.environmentName} · ${selectedPod.namespace}/${selectedPod.name} · ${selectedPod.clusterName}` : 'Read bounded pod output.'} size="lg" actions={<Button variant="secondary" onClick={() => setSelectedPod(null)}>Close</Button>}>
      {podLogs.isLoading ? <LoadingState label="Reading pod logs" /> : podLogs.error ? <ErrorState error={podLogs.error} retry={podLogs.refetch} /> : selectedPod && podLogs.data && <div className="grid gap-4"><dl className="grid gap-3 rounded-[var(--radius-md)] border bg-surface-inset p-4 text-xs sm:grid-cols-3"><div><dt className="text-muted">Workload</dt><dd className="mt-1 font-mono font-semibold">{selectedPod.workload_kind} / {selectedPod.workload}</dd></div><div><dt className="text-muted">Node</dt><dd className="mt-1 font-mono font-semibold">{podLogs.data.node || selectedPod.node || 'Pending'}</dd></div><div><dt className="text-muted">Containers</dt><dd className="mt-1 font-mono font-semibold">{podLogs.data.containers?.join(', ') || 'Unavailable'}</dd></div></dl><LiveTerminal onDock={() => setSelectedPod(null)} title={`kubernetes.${selectedPod.namespace}.${selectedPod.name}`} initialEntries={podLogs.data.items || []} streamUrl={`/api/clusters/${encodeURIComponent(selectedPod.clusterId)}/pods/${encodeURIComponent(selectedPod.namespace)}/${encodeURIComponent(selectedPod.name)}/logs/events?tail=500`} redactionNote="Known DEPLj secrets redacted before delivery; external values may still appear" /></div>}
    </Dialog>
  </section>
}

function ProjectKubernetesEnvironment({ item, onInspect }) {
  const runtime = item.runtime || {}
  const pods = runtime.pods || []
  const workloads = runtime.workloads || []
  const nodes = runtime.nodes || []
  const nodePool = runtime.node_pool || {}
  const drift = item.application?.drift_state?.status || 'unknown'
  const status = !item.available ? 'error' : ['drifted', 'blocked'].includes(drift) ? drift : item.application?.status || (pods.every((pod) => pod.ready) ? 'healthy' : 'warning')
  return <article className="p-5">
    <div className="grid gap-4 xl:grid-cols-[minmax(0,1fr)_auto] xl:items-start">
      <div><div className="flex flex-wrap items-center gap-2"><h3 className="font-semibold">{item.environment.name}</h3><Status value={status} /><span className="rounded-full bg-surface-inset px-2 py-1 font-mono text-[0.625rem] text-muted">{item.namespace}</span>{drift === 'clear' && <span className="rounded-full bg-success-soft px-2 py-1 text-[0.625rem] font-semibold text-success">desired state matches</span>}</div><p className="mt-2 text-xs text-muted"><span className="font-semibold text-foreground">{item.application?.name || 'No managed application yet'}</span> on {item.cluster.name} · {item.cluster.distribution}</p></div>
      <Link to={`/clusters?focus=${encodeURIComponent(item.cluster.id)}`} className="inline-flex min-h-9 items-center gap-2 justify-self-start rounded-[var(--radius-sm)] border bg-surface px-3 text-xs font-semibold hover:border-border-strong">Open cluster workspace<ChevronRight className="size-3.5" aria-hidden="true" /></Link>
    </div>
    {!item.available ? <div className="mt-4 rounded-[var(--radius-sm)] border border-danger/40 bg-danger-soft p-4"><p className="text-sm font-semibold text-danger">Live namespace state unavailable</p><p className="mt-1 text-xs leading-5 text-muted">{item.error?.message || 'The assigned cluster could not be observed.'}</p></div> : <>
      <div className="mt-4 grid gap-2 sm:grid-cols-3"><RuntimeMetric icon={Boxes} label="Workloads" value={workloads.length} detail={`${workloads.filter((workload) => workload.status === 'healthy').length} healthy`} /><RuntimeMetric icon={Container} label="Pods" value={`${pods.filter((pod) => pod.ready).length}/${pods.length}`} detail="ready now" /><RuntimeMetric icon={Cpu} label="Placement" value={`${nodes.length}/${nodePool.ready ?? nodePool.total ?? 0}`} detail="nodes used / ready" /></div>
      {nodePool.total === 1 && pods.length > 1 && <div className="mt-3 flex items-start gap-2 rounded-[var(--radius-sm)] bg-warning-soft px-3 py-2 text-xs text-warning"><AlertTriangle className="mt-0.5 size-4 shrink-0" aria-hidden="true" /><span>Replicas share one host failure domain. Add a ready node before treating replica count as host resilience.</span></div>}
      <div className="mt-4 grid gap-4 2xl:grid-cols-[minmax(16rem,0.7fr)_minmax(0,1.3fr)]">
        <div className="rounded-[var(--radius-md)] border bg-surface-inset p-4"><p className="font-mono text-[0.625rem] font-semibold uppercase tracking-[0.1em] text-muted">Workload readiness</p><div className="mt-3 grid gap-2">{workloads.length ? workloads.map((workload) => <div key={`${workload.kind}/${workload.name}`} className="flex items-center justify-between gap-3 text-xs"><span className="min-w-0 truncate"><span className="font-mono font-semibold">{workload.name}</span><span className="ml-2 text-muted">{workload.kind}</span></span><span className="shrink-0 font-mono text-muted">{workload.ready ?? 0}/{workload.desired ?? 0} ready</span></div>) : <p className="text-xs text-muted">No workload objects are visible in this namespace.</p>}</div>{nodes.length > 0 && <div className="mt-4 border-t pt-3"><p className="font-mono text-[0.625rem] font-semibold uppercase tracking-[0.1em] text-muted">Nodes in use</p><div className="mt-2 flex flex-wrap gap-2">{nodes.map((node) => <span key={node.name} className="rounded-[var(--radius-sm)] border bg-surface px-2 py-1 font-mono text-[0.625rem]">{node.name} · {node.pods} cluster pods</span>)}</div></div>}</div>
        <div className="overflow-hidden rounded-[var(--radius-md)] border"><div className="border-b bg-surface-inset px-4 py-3"><p className="font-mono text-[0.625rem] font-semibold uppercase tracking-[0.1em] text-muted">Replica placement</p></div>{pods.length ? <div className="scroll-cue overflow-x-auto"><table className="w-full min-w-[42rem] text-left"><thead className="font-mono text-[0.625rem] uppercase tracking-[0.08em] text-muted"><tr><th className="px-4 py-2.5">Pod</th><th className="px-4 py-2.5">Workload</th><th className="px-4 py-2.5">Node</th><th className="px-4 py-2.5">State</th><th className="px-4 py-2.5"><span className="sr-only">Inspect</span></th></tr></thead><tbody className="divide-y">{pods.map((pod) => <tr key={`${pod.namespace}/${pod.name}`} className="text-xs hover:bg-surface-muted/60"><td className="px-4 py-3 font-mono font-semibold">{pod.name}</td><td className="px-4 py-3"><p className="font-mono">{pod.workload}</p><p className="mt-1 text-[0.625rem] text-muted">{pod.workload_kind}</p></td><td className="px-4 py-3 font-mono text-muted">{pod.node || 'Pending'}</td><td className="px-4 py-3"><Status value={pod.ready ? 'healthy' : 'warning'} /><p className="mt-1 text-[0.625rem] text-muted">{pod.phase}</p></td><td className="px-4 py-3 text-right"><Button variant="ghost" size="sm" onClick={() => onInspect(pod)}><TerminalSquare className="size-3.5" aria-hidden="true" />Inspect logs</Button></td></tr>)}</tbody></table></div> : <p className="p-4 text-xs text-muted">No pods are scheduled in this namespace.</p>}</div>
      </div>
      {(runtime.issues || []).length > 0 && <div className="mt-4 grid gap-2">{runtime.issues.map((issue) => <div key={`${issue.resource}/${issue.title}`} className="flex items-start gap-2 rounded-[var(--radius-sm)] bg-warning-soft px-3 py-2 text-xs"><AlertTriangle className="mt-0.5 size-4 shrink-0 text-warning" aria-hidden="true" /><div><p className="font-semibold">{issue.title}</p><p className="mt-1 text-muted">{issue.detail}</p></div></div>)}</div>}
    </>}
  </article>
}

function RuntimeMetric({ icon: Icon, label, value, detail }) {
  return <div className="flex items-center gap-3 rounded-[var(--radius-sm)] border bg-surface-raised px-3 py-2.5"><span className="grid size-8 place-items-center rounded-[var(--radius-sm)] bg-accent-soft text-accent"><Icon className="size-4" aria-hidden="true" /></span><div><p className="font-mono text-sm font-semibold">{value}</p><p className="text-[0.625rem] text-muted">{label} · {detail}</p></div></div>
}

function SummaryValue({ label, value }) {
  return <div className="border-t pt-3 sm:border-t-0 sm:border-l sm:pl-4"><p className="font-mono text-2xl font-semibold tracking-tight">{value}</p><p className="mt-1 text-[0.6875rem] font-medium text-muted">{label}</p></div>
}

function Filter({ active, label, count, icon: Icon, onClick }) {
  return <button type="button" aria-pressed={active} onClick={onClick} className={cn('flex min-h-10 w-auto shrink-0 items-center gap-2 rounded-[var(--radius-sm)] px-2 text-left text-xs font-medium transition-colors xl:w-full', active ? 'bg-accent-soft text-accent-strong' : 'text-muted hover:bg-surface-muted hover:text-foreground')}><Icon className="size-4 shrink-0" aria-hidden="true" /><span className="min-w-0 flex-1 truncate">{label}</span><span className="rounded bg-surface px-1.5 py-0.5 font-mono text-[0.625rem] text-muted">{count}</span></button>
}

function XrayGraph({ nodes, edges, selected, onSelect }) {
  const layout = useMemo(() => buildProjectXrayLayout(nodes), [nodes])
  const positions = new Map(layout.nodes.map((node) => [node.id, node]))
  const connected = new Set(selected ? edges.flatMap((edge) => edge.source === selected.id || edge.target === selected.id ? [edge.source, edge.target] : []) : [])
  return <div className="relative"><div className="scroll-cue max-h-[44rem] min-h-[34rem] overflow-auto bg-surface-inset" style={{ backgroundImage: 'radial-gradient(var(--grid-line) 0.0625rem, transparent 0.0625rem)', backgroundSize: '1.25rem 1.25rem' }}><div className="relative" style={{ width: layout.width, height: layout.height }}><svg className="absolute inset-0 size-full" viewBox={`0 0 ${layout.width} ${layout.height}`} aria-hidden="true"><defs><marker id="xray-arrow" viewBox="0 0 8 8" refX="7" refY="4" markerWidth="7" markerHeight="7" orient="auto"><path d="M 0 0 L 8 4 L 0 8 z" fill="var(--border-strong)" /></marker><marker id="xray-arrow-active" viewBox="0 0 8 8" refX="7" refY="4" markerWidth="7" markerHeight="7" orient="auto"><path d="M 0 0 L 8 4 L 0 8 z" fill="var(--accent)" /></marker></defs>{layout.groups.map((group) => <g key={group.lane}><rect x={group.x} y="16" width={group.width} height={layout.height - 32} rx="12" fill="var(--surface)" stroke="var(--border)" strokeDasharray="4 5" /><text x={group.x + 13} y="41" fill="var(--text-muted)" fontSize="10" fontFamily="var(--font-mono)" fontWeight="600" letterSpacing="1.1">{group.label.toUpperCase()}</text></g>)}{edges.map((edge) => { const source = positions.get(edge.source); const target = positions.get(edge.target); if (!source || !target) return null; const active = selected && (edge.source === selected.id || edge.target === selected.id); const x1 = source.x + layout.nodeWidth; const y1 = source.y + 40; const x2 = target.x; const y2 = target.y + 40; const direction = x2 >= x1 ? 1 : -1; const bend = Math.max(26, Math.abs(x2 - x1) / 2); return <path key={edge.id} d={`M ${x1} ${y1} C ${x1 + bend * direction} ${y1}, ${x2 - bend * direction} ${y2}, ${x2} ${y2}`} fill="none" stroke={active ? 'var(--accent)' : 'var(--border-strong)'} strokeWidth={active ? 2 : 1.25} opacity={selected && !active ? 0.2 : 0.72} markerEnd={active ? 'url(#xray-arrow-active)' : 'url(#xray-arrow)'} /> })}</svg>{layout.nodes.map((node) => <XrayNode key={node.id} node={node} selected={selected?.id === node.id} dimmed={Boolean(selected && node.id !== selected.id && !connected.has(node.id))} onClick={() => onSelect(node)} />)}</div></div><div className="pointer-events-none absolute bottom-3 left-3 rounded-[var(--radius-sm)] border bg-surface/95 px-3 py-2 text-[0.6875rem] text-muted shadow-[var(--shadow-panel)]">Scroll to pan · Tab to move · Enter to inspect</div></div>
}

function XrayNode({ node, selected, dimmed, onClick }) {
  const Icon = KIND_ICONS[node.kind] || Box
  return <button type="button" onClick={onClick} aria-label={`${node.kind} ${node.name}, ${node.status}`} aria-pressed={selected} className={cn('absolute h-20 w-[13.5rem] rounded-[var(--radius-md)] border bg-surface-raised p-3 text-left shadow-[var(--shadow-panel)] transition-[border-color,opacity,transform] hover:-translate-y-0.5 hover:border-border-strong motion-reduce:transform-none', selected && 'border-accent ring-1 ring-accent', ATTENTION.has(node.status) && 'border-warning/70', dimmed && 'opacity-30')} style={{ left: node.x, top: node.y }}><span className="flex items-center gap-2 font-mono text-[0.5625rem] font-semibold uppercase tracking-[0.08em] text-muted"><Icon className="size-3.5 text-accent" aria-hidden="true" />{node.kind}<span className={cn('ml-auto size-2 rounded-full', ATTENTION.has(node.status) ? 'bg-warning' : 'bg-success')} aria-hidden="true" /></span><span className="mt-2 block truncate text-xs font-semibold text-foreground">{node.name}</span><span className="mt-1 block truncate text-[0.625rem] text-muted">{node.detail}</span></button>
}

function XrayList({ nodes, onSelect }) {
  return <div className="scroll-cue max-w-full overflow-x-auto"><table className="w-full min-w-[46rem] text-left"><thead className="bg-surface-inset font-mono text-[0.625rem] uppercase tracking-[0.1em] text-muted"><tr><th className="px-4 py-3">Resource</th><th className="px-4 py-3">Owner</th><th className="px-4 py-3">State</th><th className="px-4 py-3">Observed detail</th><th className="px-4 py-3"><span className="sr-only">Inspect</span></th></tr></thead><tbody className="divide-y">{nodes.map((node) => <tr key={node.id} className="text-xs hover:bg-surface-muted/60"><td className="px-4 py-3"><p className="font-mono font-semibold">{node.name}</p><p className="mt-1 text-[0.6875rem] text-muted">{node.kind}</p></td><td className="px-4 py-3 text-muted">{node.owner}</td><td className="px-4 py-3"><Status value={node.status} /></td><td className="px-4 py-3 text-muted">{node.detail}</td><td className="px-4 py-3 text-right"><Button variant="ghost" size="sm" onClick={() => onSelect(node)}>Inspect</Button></td></tr>)}</tbody></table></div>
}

function XrayInspector({ node, edges, nodes, onSelect, onClose }) {
  const Icon = KIND_ICONS[node.kind] || Box
  const byId = new Map(nodes.map((item) => [item.id, item]))
  const metadata = Object.entries(node.metadata || {}).filter(([, value]) => value !== null && value !== '' && typeof value !== 'object')
  return <aside className="border-t bg-surface-raised p-5" aria-label={`${node.name} details`}><div className="grid gap-5 xl:grid-cols-[minmax(0,0.8fr)_minmax(20rem,1fr)_auto]"><div><p className="flex items-center gap-2 font-mono text-[0.625rem] font-semibold uppercase tracking-[0.1em] text-muted"><Icon className="size-3.5 text-accent" aria-hidden="true" />{node.kind}</p><h3 className="mt-2 text-xl font-semibold">{node.name}</h3><p className="mt-1 text-xs text-muted">Owned by {node.owner}</p></div><div><div className="flex flex-wrap items-center gap-3"><Status value={node.status} /><span className="text-xs text-muted">{node.detail}</span></div>{metadata.length > 0 && <dl className="mt-4 grid gap-x-5 gap-y-3 sm:grid-cols-2">{metadata.slice(0, 6).map(([key, value]) => <div key={key}><dt className="font-mono text-[0.625rem] uppercase tracking-[0.08em] text-muted">{titleCase(key)}</dt><dd className="mt-1 break-all font-mono text-xs">{String(value)}</dd></div>)}</dl>}</div><Button variant="ghost" size="sm" aria-label="Close resource details" onClick={onClose}><X className="size-4" aria-hidden="true" /></Button></div>{edges.length > 0 && <div className="mt-5 border-t pt-4"><p className="mb-3 font-mono text-[0.625rem] font-semibold uppercase tracking-[0.1em] text-muted">Direct relationships</p><div className="flex flex-wrap gap-2">{edges.map((edge) => { const other = byId.get(edge.source === node.id ? edge.target : edge.source); return other && <button type="button" key={edge.id} onClick={() => onSelect(other)} className="rounded-[var(--radius-sm)] border bg-surface px-3 py-2 text-left text-xs hover:border-border-strong"><strong className="font-mono">{edge.relationship}</strong><span className="mx-2 text-muted">·</span>{other.kind} {other.name}</button> })}</div></div>}{node.href && <div className="mt-5"><Link to={node.href} className="inline-flex min-h-10 items-center gap-2 rounded-[var(--radius-sm)] border bg-surface px-3 text-xs font-semibold hover:border-border-strong">Open {node.kind.toLowerCase()} workspace<ChevronRight className="size-3.5" aria-hidden="true" /></Link></div>}</aside>
}

function AttentionPanel({ issues }) {
  return <Card><div className="flex items-center justify-between gap-3"><div><p className="font-mono text-[0.625rem] font-semibold uppercase tracking-[0.12em] text-muted">Needs attention</p><h3 className="mt-2 text-lg font-semibold">Operational findings</h3></div><span className={cn('grid size-9 place-items-center rounded-[var(--radius-sm)] font-mono text-sm font-semibold', issues.length ? 'bg-warning-soft text-warning' : 'bg-success-soft text-success')}>{issues.length}</span></div>{issues.length ? <div className="mt-5 grid gap-2">{issues.slice(0, 5).map((issue) => <Link key={issue.id} to={issue.href} className="group rounded-[var(--radius-sm)] border bg-surface-raised p-3 hover:border-border-strong"><div className="flex items-start gap-3"><AlertTriangle className="mt-0.5 size-4 shrink-0 text-warning" aria-hidden="true" /><div><p className="text-sm font-semibold group-hover:text-accent-strong">{issue.title}</p><p className="mt-1 text-xs leading-5 text-muted">{issue.detail}</p></div></div></Link>)}</div> : <div className="mt-5 rounded-[var(--radius-sm)] bg-success-soft p-4"><p className="text-sm font-semibold text-success">No active findings</p><p className="mt-1 text-xs leading-5 text-muted">Every observed release, runtime, service, and route is reporting a healthy state.</p></div>}</Card>
}

function Timeline({ events, onSelect }) {
  return <Card><div><p className="font-mono text-[0.625rem] font-semibold uppercase tracking-[0.12em] text-muted">Project timeline</p><h3 className="mt-2 text-lg font-semibold">What changed recently</h3></div>{events.length ? <ol className="mt-5 grid gap-1">{events.slice(0, 8).map((event) => <li key={event.id}><button type="button" onClick={() => onSelect(event.resource_id)} className="group grid w-full grid-cols-[auto_minmax(0,1fr)_auto] items-start gap-3 rounded-[var(--radius-sm)] px-2 py-2 text-left hover:bg-surface-muted"><span className="mt-1.5 size-2 rounded-full bg-accent" aria-hidden="true" /><span><span className="block text-sm font-medium group-hover:text-accent-strong">{event.message}</span><span className="mt-1 block font-mono text-[0.625rem] uppercase tracking-[0.06em] text-muted">{event.event_type ? titleCase(event.event_type) : `${titleCase(event.kind)} · ${titleCase(event.status)}`}</span></span><time className="whitespace-nowrap font-mono text-[0.625rem] text-muted">{formatTime(event.created_at)}</time></button></li>)}</ol> : <p className="mt-5 text-sm text-muted">No project events have been recorded yet.</p>}</Card>
}
