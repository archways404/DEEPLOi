import { useContext, useMemo, useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { AlertTriangle, Box, Boxes, Cable, CheckCircle2, Database, FileKey2, GitFork, Layers3, List, Maximize2, Network, RefreshCw, Route, Search, Server, Workflow, X, ZoomIn, ZoomOut } from 'lucide-react'
import { queries } from '../lib/api'
import { Button, Card, EmptyState, ErrorState, Input, LoadingState, SelectField, Status } from '../components/ui'
import { cn, formatTime } from '../lib/utils'
import { buildTopologyLayout, traceIngress } from '../lib/topology-layout'
import { Link, useSearchParams } from 'react-router'
import { useAuth } from '../app/providers'
import { TerminalPanelContext } from '../lib/terminal-panel'

const KIND_ICONS = {
  Ingress: Cable,
  Service: Route,
  Deployment: Layers3,
  StatefulSet: Database,
  DaemonSet: Network,
  Job: Workflow,
  Pod: Box,
  ConfigMap: FileKey2,
  PersistentVolumeClaim: Database,
  Node: Server,
}

export function TopologyPage() {
  const [searchParams, setSearchParams] = useSearchParams()
  const { bootstrap } = useAuth()
  const clustersQuery = useQuery({ queryKey: ['clusters'], queryFn: queries.clusters })
  const selectedClusterId = searchParams.get('cluster')
  const namespace = searchParams.get('namespace') || 'all'
  const clusters = clustersQuery.data?.items || []
  const selectedId = clusters.some((cluster) => cluster.id === selectedClusterId) ? selectedClusterId : clusters[0]?.id
  const selectedCluster = clusters.find((cluster) => cluster.id === selectedId)
  const focusedResourceId = searchParams.get('focus')
  const overview = useQuery({ queryKey: ['cluster-overview', selectedId, namespace], queryFn: () => queries.clusterOverview(selectedId, namespace), enabled: Boolean(selectedId), refetchInterval: 10_000 })

  if (clustersQuery.isLoading) return <LoadingState label="Loading topology" />
  if (clustersQuery.error) return <ErrorState error={clustersQuery.error} retry={clustersQuery.refetch} />
  if (!clusters.length) return <EmptyState icon={GitFork} title="Connect a cluster to map it" description="Topology is built from Kubernetes ownership, selectors, ingress backends, configuration references, and persistent storage." />

  const namespaceOptions = [{ value: 'all', label: 'All namespaces', detail: 'Every observed relationship' }, ...(overview.data?.namespaces || []).map((item) => ({ value: item.name, label: item.name, detail: `${item.workloads} workloads · ${item.pods} pods` }))]
  return <div className="space-y-5 signal-in">
    <header className="grid gap-4 xl:grid-cols-[minmax(0,1fr)_auto] xl:items-end">
      <div>
        <div className="mb-3 flex items-center gap-3"><span className="font-mono text-[0.6875rem] font-semibold uppercase tracking-[0.16em] text-accent">Infrastructure map</span><span className="h-px w-10 bg-border-strong" /></div>
        <h1 className="text-4xl font-semibold tracking-[-0.045em] sm:text-5xl">Topology</h1>
        <p className="mt-3 max-w-[70ch] text-sm leading-6 text-muted">Follow traffic from an ingress to a service, workload, pod, and its data dependencies. Start with the health signal; open Kubernetes detail only when you need it.</p>
      </div>
      <div className="flex items-center gap-2 rounded-[var(--radius-sm)] border bg-surface px-3 py-2 text-xs text-muted"><span className="size-2 rounded-full bg-success" aria-hidden="true" /><span>{bootstrap?.public_demo ? 'Simulated snapshot' : 'Live snapshot'}</span><span className="font-mono">{overview.data?.observed_at ? formatTime(overview.data.observed_at) : 'connecting'}</span></div>
    </header>

    {bootstrap?.public_demo && <Link className="inline-flex min-h-10 items-center text-sm font-semibold text-accent underline"
      to="/topology?cluster=demo-cluster-edge&namespace=orbit-prod&focus=orbit-prod%2FIngress%2Forbit">Diagnose the simulated Orbit route</Link>}

    <Card tone="raised" className="grid gap-4 p-4 xl:grid-cols-[minmax(17rem,0.8fr)_minmax(15rem,0.65fr)_minmax(0,1fr)_auto] xl:items-end">
      <SelectField label="Cluster" value={selectedId} onChange={(id) => setSearchParams({ cluster: id })} options={clusters.map((item) => ({ value: item.id, label: item.name, detail: `${item.ownership_class || 'external'} · ${item.distribution || 'generic'} · ${item.kubernetes_version || 'version unknown'}` }))} />
      <SelectField label="Namespace" value={namespace} onChange={(value) => setSearchParams({ cluster: selectedId, namespace: value })} options={namespaceOptions} />
      <div className="min-w-0 rounded-[var(--radius-sm)] bg-surface-inset px-3 py-2.5"><div className="flex flex-wrap items-center gap-2"><Status value={selectedCluster?.status || 'not_tested'} /><span className="font-mono text-xs font-semibold">{selectedCluster?.kubernetes_version || 'Not probed'}</span></div><p className="mt-1 truncate text-xs text-muted">{selectedCluster?.server_url || 'API endpoint stored in kubeconfig'}</p></div>
      <Button variant="secondary" size="sm" loading={overview.isFetching} onClick={() => overview.refetch()}><RefreshCw className="size-3.5" aria-hidden="true" />Refresh</Button>
    </Card>

    {overview.isLoading ? <LoadingState label="Reading cluster relationships" /> : overview.error ? <ErrorState error={overview.error} retry={overview.refetch} /> : <TopologyExplorer key={`${selectedId}:${namespace}:${focusedResourceId || ''}`} topology={overview.data.topology} cluster={selectedCluster} namespace={namespace} focusedResourceId={focusedResourceId} />}
  </div>
}

function TopologyExplorer({ topology, cluster, namespace, focusedResourceId }) {
  const openTerminal = useContext(TerminalPanelContext)
  const [search, setSearch] = useState('')
  const [kind, setKind] = useState('all')
  const [grouping, setGrouping] = useState('flow')
  const [view, setView] = useState('graph')
  const [zoom, setZoom] = useState(1)
  const [selectedId, setSelectedId] = useState(focusedResourceId)
  const kinds = useMemo(() => Object.entries(topology?.counts || {}).sort(([left], [right]) => left.localeCompare(right)), [topology])
  const filteredNodes = useMemo(() => {
    const needle = search.trim().toLowerCase()
    return (topology?.nodes || []).filter((node) => (kind === 'all' || node.kind === kind) && (!needle || `${node.kind} ${node.name} ${node.namespace} ${node.detail}`.toLowerCase().includes(needle)))
  }, [topology, search, kind])
  const visibleIds = useMemo(() => new Set(filteredNodes.map((node) => node.id)), [filteredNodes])
  const filteredEdges = useMemo(() => (topology?.edges || []).filter((edge) => visibleIds.has(edge.source) && visibleIds.has(edge.target)), [topology, visibleIds])
  const selected = filteredNodes.find((node) => node.id === selectedId) || null
  const tracePaths = useMemo(() => selected?.kind === 'Ingress' ? traceIngress(topology, selected.id) : null, [selected, topology])
  const traceEdges = useMemo(() => tracePaths && new Set(tracePaths.flatMap((path) =>
    path.slice(1).map((node, index) => JSON.stringify([path[index].id, node.id]))
  )), [tracePaths])
  const connectedIds = useMemo(() => {
    if (tracePaths) return new Set(tracePaths.flat().map((node) => node.id))
    if (!selected) return new Set()
    return new Set(filteredEdges.flatMap((edge) => edge.source === selected.id || edge.target === selected.id ? [edge.source, edge.target] : []))
  }, [selected, filteredEdges, tracePaths])
  const layout = useMemo(() => buildTopologyLayout(filteredNodes, grouping), [filteredNodes, grouping])
  const connectedEdges = selected ? filteredEdges.filter((edge) => edge.source === selected.id || edge.target === selected.id) : []
  const warningCount = filteredNodes.filter((node) => node.status !== 'healthy').length
  return <Card className="overflow-hidden p-0">
    <div className="grid border-b xl:grid-cols-[15rem_minmax(0,1fr)_auto]">
      <div className="border-b p-4 xl:border-b-0 xl:border-r"><p className="font-mono text-[0.625rem] font-semibold uppercase tracking-[0.12em] text-muted">{cluster?.name}</p><p className="mt-1 text-sm font-semibold">{namespace === 'all' ? 'Entire cluster' : namespace}</p></div>
      <div className="border-b p-3 xl:border-b-0"><Input label="Search resources" hideLabel value={search} onChange={(event) => setSearch(event.target.value)} placeholder="Search resources…" /></div>
      <div className="flex flex-wrap items-center gap-1 p-3" aria-label="Topology view controls">
        <Button variant={view === 'graph' ? 'secondary' : 'ghost'} size="sm" aria-pressed={view === 'graph'} onClick={() => setView('graph')}><GitFork className="size-3.5" aria-hidden="true" />Graph</Button>
        <Button variant={view === 'list' ? 'secondary' : 'ghost'} size="sm" aria-pressed={view === 'list'} onClick={() => setView('list')}><List className="size-3.5" aria-hidden="true" />List</Button>
      </div>
    </div>

    <div className="grid min-h-[38rem] xl:grid-cols-[15rem_minmax(0,1fr)]">
      <aside className="border-b bg-surface-inset/60 p-3 xl:border-b-0 xl:border-r" aria-label="Resource filters">
        <div className="mb-3 flex items-center justify-between px-2"><p className="font-mono text-[0.625rem] font-semibold uppercase tracking-[0.12em] text-muted">Resources</p><span className="font-mono text-[0.6875rem] text-muted">{filteredNodes.length}</span></div>
        {topology?.truncated && <div className="mb-3 rounded-[var(--radius-sm)] bg-warning-soft px-2 py-2 text-[0.6875rem] leading-4 text-warning">Large snapshot capped. Choose a namespace to see a complete path.</div>}
        <div className="grid gap-1">
          <ResourceFilter active={kind === 'all'} label="Show all" count={topology?.nodes?.length || 0} icon={Boxes} onClick={() => setKind('all')} />
          {kinds.map(([name, count]) => <ResourceFilter key={name} active={kind === name} label={displayKindPlural(name)} count={count} icon={KIND_ICONS[name] || Box} onClick={() => setKind(name)} />)}
        </div>
        <div className="mt-5 border-t pt-4"><p className="px-2 font-mono text-[0.625rem] font-semibold uppercase tracking-[0.12em] text-muted">Snapshot health</p><div className="mt-3 grid gap-2 px-2 text-xs"><span className="flex items-center justify-between"><span className="flex items-center gap-2"><CheckCircle2 className="size-3.5 text-success" aria-hidden="true" />Healthy</span><strong className="font-mono">{filteredNodes.length - warningCount}</strong></span><span className="flex items-center justify-between"><span className="flex items-center gap-2"><AlertTriangle className="size-3.5 text-warning" aria-hidden="true" />Attention</span><strong className="font-mono">{warningCount}</strong></span></div></div>
      </aside>

      <section className="min-w-0 overflow-hidden" aria-label="Cluster topology">
        <div className="flex flex-wrap items-center justify-between gap-3 border-b bg-surface px-3 py-2">
          <div className="flex items-center gap-1" role="group" aria-label="Group resources">
            <span className="mr-2 text-xs text-muted">Group</span>
            <Button variant={grouping === 'flow' ? 'secondary' : 'ghost'} size="sm" aria-pressed={grouping === 'flow'} onClick={() => setGrouping('flow')}>By flow</Button>
            <Button variant={grouping === 'namespace' ? 'secondary' : 'ghost'} size="sm" aria-pressed={grouping === 'namespace'} onClick={() => setGrouping('namespace')}>By namespace</Button>
          </div>
          {view === 'graph' && <div className="flex items-center gap-1" role="group" aria-label="Zoom controls"><Button variant="ghost" size="sm" aria-label="Zoom out" disabled={zoom <= 0.7} onClick={() => setZoom((value) => Math.max(0.7, Number((value - 0.1).toFixed(1))))}><ZoomOut className="size-4" aria-hidden="true" /></Button><span className="min-w-12 text-center font-mono text-[0.6875rem] text-muted">{Math.round(zoom * 100)}%</span><Button variant="ghost" size="sm" aria-label="Zoom in" disabled={zoom >= 1.3} onClick={() => setZoom((value) => Math.min(1.3, Number((value + 0.1).toFixed(1))))}><ZoomIn className="size-4" aria-hidden="true" /></Button><Button variant="ghost" size="sm" aria-label="Reset zoom" onClick={() => setZoom(1)}><Maximize2 className="size-4" aria-hidden="true" /></Button></div>}
        </div>
        {!filteredNodes.length ? <EmptyState icon={Search} title="No resources match" description="Clear the search or choose another resource type." action={<Button variant="secondary" onClick={() => { setSearch(''); setKind('all') }}>Clear filters</Button>} /> : view === 'list' ? <TopologyList nodes={filteredNodes} onSelect={(node) => setSelectedId(node.id)} /> : <div className="relative"><TopologyGraph layout={layout} edges={filteredEdges} selected={selected} connectedIds={connectedIds} traceEdges={traceEdges} zoom={zoom} onSelect={(node) => setSelectedId(node.id)} /><div className="pointer-events-none absolute bottom-3 left-3 rounded-[var(--radius-sm)] border bg-surface/95 px-3 py-2 text-[0.6875rem] text-muted shadow-[var(--shadow-panel)]">Scroll to pan · Tab to move · Enter to inspect</div></div>}
      </section>
    </div>

    {selected && <ResourceInspector node={selected} edges={connectedEdges} nodes={filteredNodes} onClose={() => setSelectedId(null)} />}
    {tracePaths && <IngressTrace paths={tracePaths}
      onLogs={(pod, workload) => openTerminal({ pod: {
        ...pod, clusterId: cluster.id, workload: workload?.name || 'Unknown', workload_kind: workload?.kind || 'Pod',
      } })} /> }
  </Card>
}

function IngressTrace({ paths, onLogs }) {
  return <section className="space-y-3 border-t bg-surface p-5" aria-labelledby="ingress-trace-title">
    <h2 id="ingress-trace-title" className="text-balance text-lg font-semibold">Request path</h2>
    <p className="text-pretty text-sm text-muted">Follow observed selectors and ownership to the pods behind this ingress.</p>
    <ul className="grid gap-3">
      {paths.map((path) => {
        const last = path.at(-1)
        const pod = last.kind === 'Pod' ? last : null
        const workload = path.find((node) => node.lane === 'workload')
        return <li key={JSON.stringify(path.map((node) => node.id))} className="space-y-2 rounded-md border p-3">
          <ol className="flex flex-wrap gap-2" aria-label="Resources on this path">
            {path.map((node) => <li key={node.id} className="min-w-0 rounded-md border bg-surface-inset px-3 py-2">
              <p className="text-xs text-muted">{node.kind}</p>
              <p className="break-all font-mono text-xs font-semibold">{node.name}</p>
              {node.status !== 'healthy' && <p className="mt-1 break-words text-xs font-semibold text-warning">{node.detail}</p>}
            </li>)}
          </ol>
          {pod ? <Button variant="secondary" size="sm" onClick={() => onLogs(pod, workload)}>Open logs for {pod.name}</Button>
            : <p className="text-xs text-muted">This snapshot has no pod beyond {last.name}.</p>}
        </li>
      })}
    </ul>
  </section>
}

function ResourceFilter({ active, label, count, icon: Icon, onClick }) {
  return <button type="button" aria-pressed={active} onClick={onClick} className={cn('flex min-h-10 w-full items-center gap-2 rounded-[var(--radius-sm)] px-2 text-left text-xs font-medium transition-colors', active ? 'bg-accent-soft text-accent-strong' : 'text-muted hover:bg-surface-muted hover:text-foreground')}><Icon className="size-4 shrink-0" aria-hidden="true" /><span className="min-w-0 flex-1 truncate">{label}</span><span className="rounded bg-surface px-1.5 py-0.5 font-mono text-[0.625rem] text-muted">{count}</span></button>
}

function TopologyGraph({ layout, edges, selected, connectedIds, traceEdges, zoom, onSelect }) {
  const positions = new Map(layout.nodes.map((node) => [node.id, node]))
  return <div className="scroll-cue max-h-[46rem] min-h-[38rem] overflow-auto bg-surface-inset" style={{ backgroundImage: 'radial-gradient(var(--grid-line) 0.0625rem, transparent 0.0625rem)', backgroundSize: '1.25rem 1.25rem' }}>
    <div style={{ width: layout.width * zoom, height: layout.height * zoom }}>
      <div className="relative origin-top-left" style={{ width: layout.width, height: layout.height, transform: `scale(${zoom})` }}>
        <svg className="absolute inset-0 size-full" viewBox={`0 0 ${layout.width} ${layout.height}`} aria-hidden="true"><defs><marker id="topology-arrow" viewBox="0 0 8 8" refX="7" refY="4" markerWidth="7" markerHeight="7" orient="auto"><path d="M 0 0 L 8 4 L 0 8 z" fill="var(--border-strong)" /></marker><marker id="topology-arrow-active" viewBox="0 0 8 8" refX="7" refY="4" markerWidth="7" markerHeight="7" orient="auto"><path d="M 0 0 L 8 4 L 0 8 z" fill="var(--accent)" /></marker></defs>{layout.groups.map((group) => <g key={group.key}><rect x={group.x} y="18" width={group.width} height={layout.height - 36} rx="12" fill="var(--surface)" stroke="var(--border)" strokeDasharray="4 5" /><text x={group.x + 14} y="43" fill="var(--text-muted)" fontSize="10" fontFamily="var(--font-mono)" fontWeight="600" letterSpacing="1.1">{group.label.toUpperCase()}</text></g>)}{edges.map((edge) => { const source = positions.get(edge.source); const target = positions.get(edge.target); if (!source || !target) return null; const active = traceEdges ? traceEdges.has(JSON.stringify([edge.source, edge.target])) && ['routes', 'owns'].includes(edge.relationship) : selected && (edge.source === selected.id || edge.target === selected.id); const forward = target.x >= source.x; const x1 = forward ? source.x + 220 : source.x; const y1 = source.y + 39; const x2 = forward ? target.x : target.x + 220; const y2 = target.y + 39; const bend = Math.max(28, Math.abs(x2 - x1) / 2); const direction = forward ? 1 : -1; return <path key={edge.id} d={`M ${x1} ${y1} C ${x1 + bend * direction} ${y1}, ${x2 - bend * direction} ${y2}, ${x2} ${y2}`} fill="none" stroke={active ? 'var(--accent)' : 'var(--border-strong)'} strokeWidth={active ? 2 : 1.25} opacity={selected && !active ? 0.24 : 0.72} markerEnd={active ? 'url(#topology-arrow-active)' : 'url(#topology-arrow)'} /> })}</svg>
        {layout.nodes.map((node) => <TopologyNode key={node.id} node={node} selected={selected?.id === node.id} dimmed={Boolean(selected && node.id !== selected.id && !connectedIds.has(node.id))} onClick={() => onSelect(node)} />)}
      </div>
    </div>
  </div>
}

function TopologyNode({ node, selected, dimmed, onClick }) {
  const Icon = KIND_ICONS[node.kind] || Box
  return <button type="button" onClick={onClick} aria-label={`${node.kind} ${node.name}, ${node.detail}, ${node.status}`} aria-pressed={selected} className={cn('absolute h-[4.875rem] w-[13.75rem] rounded-[var(--radius-md)] border bg-surface-raised p-3 text-left shadow-[var(--shadow-panel)] transition-[border-color,opacity,transform] hover:-translate-y-0.5 hover:border-border-strong motion-reduce:transform-none', selected && 'border-accent ring-1 ring-accent', node.status !== 'healthy' && 'border-warning/70', dimmed && 'opacity-35')} style={{ left: node.x, top: node.y }}><span className="flex items-center gap-2 font-mono text-[0.5625rem] font-semibold uppercase tracking-[0.08em] text-muted"><Icon className="size-3.5 text-accent" aria-hidden="true" />{displayKind(node.kind)}<span className={cn('ml-auto size-2 rounded-full', node.status === 'healthy' ? 'bg-success' : node.status === 'critical' ? 'bg-danger' : 'bg-warning')} aria-hidden="true" /></span><span className="mt-2 block truncate text-xs font-semibold text-foreground">{node.name}</span><span className="mt-1 flex items-center justify-between gap-2 text-[0.625rem] text-muted"><span className="truncate">{node.detail}</span><span className="shrink-0 font-mono">{node.namespace}</span></span></button>
}

function TopologyList({ nodes, onSelect }) {
  return <div className="scroll-cue min-w-0 max-w-full overflow-x-auto"><table className="w-full min-w-[44rem] text-left"><thead className="bg-surface-inset font-mono text-[0.625rem] uppercase tracking-[0.1em] text-muted"><tr><th className="px-4 py-3">Resource</th><th className="px-4 py-3">Namespace</th><th className="px-4 py-3">Health</th><th className="px-4 py-3">Observed state</th><th className="px-4 py-3"><span className="sr-only">Inspect</span></th></tr></thead><tbody className="divide-y">{nodes.map((node) => <tr key={node.id} className="text-xs hover:bg-surface-muted/60"><td className="px-4 py-3"><p className="font-mono font-semibold">{node.name}</p><p className="mt-1 text-[0.6875rem] text-muted">{displayKind(node.kind)}</p></td><td className="px-4 py-3 font-mono text-muted">{node.namespace}</td><td className="px-4 py-3"><Status value={node.status === 'healthy' ? 'healthy' : 'manual_action_required'} /></td><td className="px-4 py-3 text-muted">{node.detail}</td><td className="px-4 py-3 text-right"><Button variant="ghost" size="sm" onClick={() => onSelect(node)}>Inspect</Button></td></tr>)}</tbody></table></div>
}

function ResourceInspector({ node, edges, nodes, onClose }) {
  const Icon = KIND_ICONS[node.kind] || Box
  const nodeById = new Map(nodes.map((item) => [item.id, item]))
  return <aside className="border-t bg-surface-raised p-5" aria-label={`${node.name} resource details`}><div className="grid gap-5 xl:grid-cols-[minmax(0,1fr)_minmax(22rem,0.75fr)_auto]"><div><div className="flex items-center gap-2 font-mono text-[0.625rem] font-semibold uppercase tracking-[0.1em] text-muted"><Icon className="size-3.5 text-accent" aria-hidden="true" />{displayKind(node.kind)}</div><h2 className="mt-2 text-xl font-semibold">{node.name}</h2><p className="mt-1 font-mono text-xs text-muted">{node.namespace}</p></div><div><p className="text-xs font-semibold">Observed state</p><div className="mt-2 flex items-center gap-3"><Status value={node.status === 'healthy' ? 'healthy' : 'manual_action_required'} /><span className="text-xs text-muted">{node.detail}</span></div><p className="mt-3 text-xs leading-5 text-muted">{resourceExplanation(node.kind)}</p></div><Button variant="ghost" size="sm" aria-label="Close resource details" onClick={onClose}><X className="size-4" aria-hidden="true" /></Button></div>{edges.length > 0 && <div className="mt-5 border-t pt-4"><p className="mb-3 font-mono text-[0.625rem] font-semibold uppercase tracking-[0.1em] text-muted">Direct relationships</p><div className="flex flex-wrap gap-2">{edges.map((edge) => { const other = nodeById.get(edge.source === node.id ? edge.target : edge.source); return other && <span key={edge.id} className="rounded-[var(--radius-sm)] border bg-surface px-3 py-2 text-xs"><strong className="font-mono">{edge.relationship}</strong><span className="mx-2 text-muted">·</span>{other.kind} {other.name}</span> })}</div></div>}</aside>
}

function displayKind(kind) {
  return kind === 'PersistentVolumeClaim' ? 'Persistent volume' : kind.replace(/([a-z])([A-Z])/g, '$1 $2')
}

function displayKindPlural(kind) {
  const label = displayKind(kind)
  return label.endsWith('s') ? label : `${label}s`
}

function resourceExplanation(kind) {
  const explanations = {
    Ingress: 'The public entry rule that matches a host or path and sends traffic to a Service.',
    Service: 'A stable internal address that routes requests to the matching application workload.',
    Deployment: 'Keeps replaceable application pods at the requested version and replica count.',
    StatefulSet: 'Keeps stable identities for stateful pods such as databases and queues.',
    Pod: 'A currently running application unit. Its owner recreates it when replacement is safe.',
    ConfigMap: 'Non-secret runtime configuration mounted or exposed to a workload.',
    PersistentVolumeClaim: 'A request for durable storage that survives replacement of a pod.',
    Node: 'A cluster machine that provides CPU, memory, networking, and disk to workloads.',
  }
  return explanations[kind] || 'A Kubernetes resource observed in this cluster snapshot.'
}
