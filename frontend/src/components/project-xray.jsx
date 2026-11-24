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
  Workflow,
  X,
} from 'lucide-react'
import { queries } from '../lib/api'
import { buildProjectXrayLayout } from '../lib/project-xray-layout'
import { cn, formatTime, titleCase } from '../lib/utils'
import { Button, Card, EmptyState, ErrorState, Input, LoadingState, Status } from './ui'

const KIND_ICONS = {
  Repository: GitBranch,
  Project: Box,
  Environment: GitFork,
  Release: PackageCheck,
  Image,
  Deployment: Container,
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

    <div className="grid gap-5 xl:grid-cols-[0.82fr_1.18fr]">
      <AttentionPanel issues={query.data.issues} />
      <Timeline events={query.data.timeline} onSelect={(id) => { if (visibleIds.has(id)) setSelectedId(id) }} />
    </div>
  </div>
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
