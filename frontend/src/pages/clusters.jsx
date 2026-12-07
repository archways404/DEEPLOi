import { LocalK3sControls } from '../components/local-k3s-controls'
import { SmokeCheckResult } from '../components/deployment-smoke-check'
import { useCallback, useId, useState } from 'react'
import { KubernetesReleaseHistory } from '../components/kubernetes-release-history'
import { Link, useSearchParams } from 'react-router'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { AlertTriangle, Boxes, Check, CheckCircle2, ChevronDown, CloudCog, Copy, Cpu, Database, ExternalLink, FileCode2, Gauge, Layers3, MemoryStick, Network, PlugZap, Plus, RefreshCw, Route, ShieldCheck, TerminalSquare, Unplug, Workflow } from 'lucide-react'
import { api, queries } from '../lib/api'
import { useAuth } from '../app/providers'
import { Button, Card, Dialog, EmptyState, ErrorState, Input, LoadingState, SelectField, Status, Textarea } from '../components/ui'
import { LiveTerminal } from '../components/live-terminal'
import { ApplicationPlanDialog } from './kubernetes-application-planner'
import { scalingLabel } from '../lib/kubernetes-application'
import { cn, formatTime, shortSha, titleCase } from '../lib/utils'

export function ClustersPage() {
  const { bootstrap, user } = useAuth()
  const localControls = Boolean(bootstrap?.local_k3s && user?.role === "owner")
  const publicDemo = Boolean(bootstrap?.public_demo)
  const [searchParams, setSearchParams] = useSearchParams()
  const clustersQuery = useQuery({ queryKey: ['clusters'], queryFn: queries.clusters, refetchInterval: localControls ? 6000 : false })
  const environmentsQuery = useQuery({ queryKey: ['environments'], queryFn: queries.allEnvironments })
  const client = useQueryClient()
  const [selectedClusterId, setSelectedClusterId] = useState(() => searchParams.get('focus'))
  const [namespace, setNamespace] = useState('all')
  const [connectOpen, setConnectOpen] = useState(() => searchParams.get('connect') === 'true')
  const [fullOpen, setFullOpen] = useState(() => searchParams.get('install') === 'true')
  const [plannerRequested, setPlannerRequested] = useState(false)
  const requestedPlan = searchParams.get('plan')
  const plannerOpen = plannerRequested || requestedPlan === 'true' || requestedPlan === 'image'
  const closePlanner = useCallback(() => {
    setPlannerRequested(false)
    if (requestedPlan) {
      setSearchParams((current) => {
        const next = new URLSearchParams(current)
        next.delete('plan')
        return next
      }, { replace: true })
    }
  }, [requestedPlan, setSearchParams])
  const [metricsPlanOpen, setMetricsPlanOpen] = useState(false)
  const [disconnectOpen, setDisconnectOpen] = useState(false)
  const [selectedPod, setSelectedPod] = useState(null)
  const [method, setMethod] = useState('k3s')
  const [form, setForm] = useState({ name: 'Home cluster', provider: 'kubernetes', distribution: 'k3s', context_name: '', default_namespace: 'deplj-system', kubeconfig: '' })
  const clusters = clustersQuery.data?.items || []
  const previewId = searchParams.get('preview')
  const previewEnvironment = useQuery({ queryKey: ['kubernetes-preview', previewId],
    queryFn: () => api(`/kubernetes-previews/${encodeURIComponent(previewId)}`), enabled: Boolean(previewId) })
  const focusedEnvironmentId = previewId || searchParams.get('environment')
  const focusedEnvironment = previewId ? previewEnvironment.data
    : (environmentsQuery.data?.items || []).find((environment) => environment.id === focusedEnvironmentId)
  const selectedId = selectedClusterId || focusedEnvironment?.cluster_id || clusters[0]?.id
  const selectedCluster = clusters.find((cluster) => cluster.id === selectedId)
  const overview = useQuery({ queryKey: ['cluster-overview', selectedId, namespace], queryFn: () => queries.clusterOverview(selectedId, namespace), enabled: Boolean(selectedId), refetchInterval: 10_000 })
  const podLogs = useQuery({ queryKey: ['cluster-pod-logs', selectedId, selectedPod?.namespace, selectedPod?.name], queryFn: () => queries.clusterPodLogs(selectedId, selectedPod.namespace, selectedPod.name, 500), enabled: Boolean(selectedId && selectedPod) })
  const metricsPlan = useQuery({ queryKey: ['metrics-server-plan', selectedId], queryFn: () => queries.metricsServerPlan(selectedId), enabled: Boolean(selectedId && metricsPlanOpen) })
  const applications = useQuery({ queryKey: ['cluster-applications', selectedId], queryFn: () => queries.clusterApplications(selectedId), enabled: Boolean(selectedId), refetchInterval: (query) => query.state.data?.items?.some((item) => ['queued', 'applying'].includes(item.status)) ? 2_000 : false })
  const save = useMutation({
    mutationFn: () => api('/clusters', { method: 'POST', body: form }),
    onSuccess: async ({ id }) => {
      await client.invalidateQueries({ queryKey: ['clusters'] })
      setSelectedClusterId(id)
      setNamespace('all')
      setSelectedPod(null)
      setForm((current) => ({ ...current, kubeconfig: '' }))
      setConnectOpen(false)
    },
  })
  const test = useMutation({ mutationFn: (id) => api(`/clusters/${id}/test`, { method: 'POST' }), onSuccess: async (_data, id) => { await client.invalidateQueries({ queryKey: ['clusters'] }); await client.invalidateQueries({ queryKey: ['cluster-overview', id] }) } })
  const disconnect = useMutation({ mutationFn: (id) => api(`/clusters/${id}`, { method: 'DELETE' }), onSuccess: async () => { setDisconnectOpen(false); setSelectedClusterId(null); await client.invalidateQueries({ queryKey: ['clusters'] }) } })

  if (clustersQuery.isLoading || environmentsQuery.isLoading) return <LoadingState label="Loading Kubernetes" />
  if (clustersQuery.error || environmentsQuery.error) return <ErrorState error={clustersQuery.error || environmentsQuery.error} retry={() => { clustersQuery.refetch(); environmentsQuery.refetch() }} />

  return <div className="space-y-6 signal-in">
    <header className="grid gap-5 lg:grid-cols-[minmax(0,1fr)_auto] lg:items-end">
      <h1 className="text-4xl font-semibold tracking-tight">Kubernetes</h1>
      <div className="flex flex-wrap gap-2"><Button variant="secondary" onClick={() => setPlannerRequested(true)}><FileCode2 className="size-4" aria-hidden="true" />Plan application</Button>{!publicDemo && <><Button variant="secondary" onClick={() => setFullOpen(true)}><Workflow className="size-4" aria-hidden="true" />DEPLj Full preview</Button><Button onClick={() => setConnectOpen(true)}><Plus className="size-4" aria-hidden="true" />Connect cluster</Button></>}</div>
    </header>

    {localControls && <LocalK3sControls cluster={clusters.find((cluster) => isLocalCluster(cluster.id))} />}

    {!clusters.length ? <EmptyState icon={CloudCog} title="Connect a Kubernetes control plane" description="Start with one k3s server or add an existing kubeconfig. DEPLj verifies the API before showing workloads." action={<Button onClick={() => setConnectOpen(true)}>Connect the first cluster</Button>} /> : <>
      <ClusterCommandBar publicDemo={publicDemo} localControls={localControls} clusters={clusters} selectedId={selectedId} onSelect={(id) => { setSelectedClusterId(id); setNamespace('all'); setSelectedPod(null) }} cluster={selectedCluster} namespace={namespace} onNamespace={setNamespace} overview={overview.data} onRefresh={() => overview.refetch()} refreshing={overview.isFetching} onTest={() => test.mutate(selectedId)} testing={test.isPending} onDisconnect={() => setDisconnectOpen(true)} />

      {test.error && <ErrorState error={test.error} />}
      <ManagedApplicationsPanel query={applications} cluster={selectedCluster} overview={overview.error ? null : overview.data} onPlan={() => setPlannerRequested(true)} />

      {overview.isLoading ? <LoadingState label="Reading cluster resources" /> : overview.error ? <ErrorState error={overview.error} retry={overview.refetch} /> : <ClusterWorkspace data={overview.data} cluster={selectedCluster} onReviewMetrics={() => setMetricsPlanOpen(true)} onInspectPod={setSelectedPod} />}
    </>}

    <ConnectClusterDialog open={!publicDemo && connectOpen} onClose={() => setConnectOpen(false)} method={method} setMethod={setMethod} form={form} setForm={setForm} save={save} />
    {fullOpen && <ManagedHostDialog open initialAddress={bootstrap?.full_setup ? bootstrap.defaults?.host_address : undefined} onClose={() => setFullOpen(false)} onRegistered={async (clusterId) => { await client.invalidateQueries({ queryKey: ['clusters'] }); setSelectedClusterId(clusterId) }} />}
    <MetricsServerPlanDialog open={metricsPlanOpen} onClose={() => setMetricsPlanOpen(false)} query={metricsPlan} />
    <Dialog open={disconnectOpen} onClose={() => setDisconnectOpen(false)} title="Disconnect external cluster" description={`Remove ${selectedCluster?.name || 'this cluster'} from DEPLj without changing the Kubernetes control plane.`} destructive actions={<><Button variant="secondary" onClick={() => setDisconnectOpen(false)}>Keep connection</Button><Button variant="danger" loading={disconnect.isPending} onClick={() => disconnect.mutate(selectedId)}><Unplug className="size-4" aria-hidden="true" />Disconnect cluster</Button></>}>
      <div className="grid gap-4"><div className="rounded-[var(--radius-md)] border bg-surface-inset p-4"><p className="text-sm font-semibold">Workloads remain running</p><p className="mt-2 text-xs leading-5 text-muted">DEPLj removes the encrypted kubeconfig and its local application inventory. It does not delete namespaces, workloads, services, volumes, nodes, or the cluster itself.</p></div>{disconnect.error && <ErrorState error={disconnect.error} />}</div>
    </Dialog>
    <Dialog open={Boolean(selectedPod)} onClose={() => setSelectedPod(null)} title="Inspect Kubernetes pod" description={selectedPod ? `${selectedPod.namespace}/${selectedPod.name} on ${selectedPod.node || 'an unassigned node'}` : 'Read bounded pod output.'} size="lg" actions={<Button variant="secondary" onClick={() => setSelectedPod(null)}>Close</Button>}>
      {podLogs.isLoading ? <LoadingState label="Reading pod logs" /> : podLogs.error ? <ErrorState error={podLogs.error} retry={podLogs.refetch} /> : selectedPod && podLogs.data && <div className="grid gap-4"><dl className="grid gap-3 rounded-[var(--radius-md)] border bg-surface-inset p-4 text-xs sm:grid-cols-3"><div><dt className="text-muted">Workload</dt><dd className="mt-1 font-mono font-semibold">{selectedPod.workload_kind} / {selectedPod.workload}</dd></div><div><dt className="text-muted">Node</dt><dd className="mt-1 font-mono font-semibold">{podLogs.data.node || selectedPod.node || 'Pending'}</dd></div><div><dt className="text-muted">Containers</dt><dd className="mt-1 font-mono font-semibold">{podLogs.data.containers?.join(', ') || 'Unavailable'}</dd></div></dl><LiveTerminal onDock={() => setSelectedPod(null)} title={`kubernetes.${selectedPod.namespace}.${selectedPod.name}`} initialEntries={podLogs.data.items || []} streamUrl={`/api/clusters/${encodeURIComponent(selectedId)}/pods/${encodeURIComponent(selectedPod.namespace)}/${encodeURIComponent(selectedPod.name)}/logs/events?tail=500`} redactionNote="Known DEPLj secrets redacted before delivery; external values may still appear" /></div>}
    </Dialog>
    {plannerOpen && previewId && previewEnvironment.isPending && <LoadingState label="Loading the pull request preview" />}
    {plannerOpen && previewId && previewEnvironment.error && <ErrorState error={previewEnvironment.error} />}
    {plannerOpen && (!previewId || focusedEnvironment) && <ApplicationPlanDialog
      key={`${requestedPlan || 'image'}:${focusedEnvironmentId || ''}:${focusedEnvironment?.id || ''}`}
      mode={focusedEnvironmentId || requestedPlan === 'true' ? 'manifest' : 'image'}
      clusters={clusters}
      selectedCluster={selectedCluster}
      environmentId={focusedEnvironmentId}
      environment={focusedEnvironment}
      demo={clustersQuery.data?.demo_mode}
      onClose={closePlanner}
      onConnect={() => { closePlanner(); setConnectOpen(true) }}
      onQueued={(clusterId) => {
        setSelectedClusterId(clusterId)
        setNamespace('all')
        setSelectedPod(null)
      }}
    />}
  </div>
}

function ManagedApplicationsPanel({ query, cluster, overview, onPlan }) {
  if (query.isLoading) return <LoadingState label="Loading managed applications" />
  if (query.error) return <ErrorState error={query.error} retry={query.refetch} />
  const items = query.data?.items || []
  return <Card className="overflow-hidden p-0">
    <div className="flex flex-wrap items-center justify-between gap-3 border-b px-5 py-4"><div><div className="flex items-center gap-2"><Layers3 className="size-4 text-accent" aria-hidden="true" /><h2 className="font-semibold">Managed applications</h2></div><p className="mt-1 text-xs text-muted">Server-side apply preserves stable databases and changes only the resources described by each plan.</p></div><Button variant="secondary" size="sm" onClick={onPlan}><FileCode2 className="size-3.5" aria-hidden="true" />Plan application</Button></div>
    {!items.length ? <div className="p-5"><EmptyState icon={CloudCog} title="No applications managed yet" description={`Create a guarded plan for ${cluster?.name || 'this cluster'}, review the generated YAML, and apply it without leaving the console.`} action={<Button onClick={onPlan}>Plan the first application</Button>} /></div> : <div className="divide-y">{items.map((item) => <ManagedApplicationRow key={item.id} item={item} clusterId={cluster.id} overview={overview} />)}</div>}
  </Card>
}

function ManagedApplicationRow({ item, clusterId, overview }) {
  const desiredResources = item.desired_state?.resources?.length || 0
  const drift = item.drift_state || {}
  return <article className="grid gap-4 px-5 py-4 md:grid-cols-[minmax(0,1fr)_auto] md:items-start"><div className="min-w-0"><div className="flex flex-wrap items-center gap-2"><h3 className="font-mono text-sm font-semibold">{item.application}</h3><Status value={item.status} />{item.environment_name && <span className="rounded-full bg-info-soft px-2 py-1 text-[0.625rem] font-semibold text-info">{item.project_name} / {item.environment_name}</span>}{['drifted','blocked'].includes(drift.status) && <span className="rounded-full bg-warning-soft px-2 py-1 text-[0.625rem] font-semibold text-warning">{drift.code === 'ownership_conflict' ? 'Ownership conflict' : 'Drift detected'}</span>}</div><p className="mt-1 text-xs text-muted">Namespace <span className="font-mono text-foreground">{item.namespace}</span> · {item.components.length} workloads · {item.migrations.length} migrations{desiredResources > 0 ? ` · ${desiredResources} desired resources` : ''}</p>{item.commit_sha && <p className="mt-1 text-xs text-muted">Commit <code title={item.commit_sha}>{shortSha(item.commit_sha)}</code></p>}<ul aria-label={`${item.application} component scaling`} className="mt-3 flex flex-wrap gap-2">{item.components.map((component) => <ComponentScaling key={component.name} item={item} component={component} overview={overview} />)}</ul>{item.last_error && <div className="mt-3 rounded-[var(--radius-sm)] border bg-danger-soft px-3 py-2 text-xs text-danger"><p className="font-semibold">Apply blocked without force takeover</p><p className="mt-1 leading-5">{item.last_error}</p></div>}</div><div className="text-left md:text-right"><p className="font-mono text-[0.6875rem] text-muted">{item.manifest_hash.slice(0, 12)}</p><p className="mt-1 text-[0.6875rem] text-muted">{item.applied_at ? `applied ${formatTime(item.applied_at)}` : item.job_id ? `job ${item.job_id.slice(0, 8)}` : 'awaiting apply'}</p><p className="mt-2 text-[0.6875rem] text-muted">manager <span className="font-mono text-foreground">{item.desired_state?.field_manager || 'not recorded'}</span></p></div><div className="sm:col-span-2"><SmokeCheckResult check={item.smoke_check} /><KubernetesReleaseHistory clusterId={clusterId} application={item} /></div></article>
}

function ComponentScaling({ item, component, overview }) {
  const name = `${item.application}-${component.name}`
  const kind = component.workload || (component.role === 'stateful' || component.role === 'database' ? 'StatefulSet' : 'Deployment')
  const liveWorkload = overview?.workloads?.find((entry) => entry.namespace === item.namespace && entry.name === name && entry.kind === kind)
  const recordedWorkload = item.observed_state?.workloads?.find((entry) => entry.name === name)
  const liveAutoscaler = overview?.autoscalers?.find((entry) => entry.namespace === item.namespace && entry.name === name && entry.target === name)
  const recordedAutoscaler = item.observed_state?.autoscalers?.find((entry) => entry.name === name)
  const desired = liveWorkload?.desired ?? recordedWorkload?.target_replicas
  const ready = liveWorkload?.ready ?? recordedWorkload?.ready_replicas
  const autoscaler = liveAutoscaler ?? recordedAutoscaler

  return <li className="flex w-full min-w-0 flex-wrap items-center gap-x-2 gap-y-1 rounded-[var(--radius-sm)] bg-surface-inset px-2.5 py-2 text-[0.6875rem] sm:w-auto">
    <span className="whitespace-nowrap font-mono font-semibold text-foreground">{component.name}</span>
    <span className="whitespace-nowrap text-muted">{scalingLabel(component)}</span>
    {desired != null && ready != null && <span className="whitespace-nowrap font-mono text-muted">{liveWorkload ? 'Live' : 'Recorded'} {ready}/{desired} ready</span>}
    {autoscaler && <span className="whitespace-nowrap font-mono text-accent-strong">{liveAutoscaler ? 'Live' : 'Recorded'} HPA {autoscaler.current_replicas ?? 'unknown'} → {autoscaler.desired_replicas ?? 'unknown'}</span>}
  </li>
}

function isLocalCluster(id) {
  return /^deplj-k3s-[0-9a-f]{32}$/.test(id || '')
}

function ClusterCommandBar({ publicDemo, localControls, clusters, selectedId, onSelect, cluster, namespace, onNamespace, overview, onRefresh, refreshing, onTest, testing, onDisconnect }) {
  const managed = cluster?.ownership_class === 'managed'
  const namespaceOptions = [{ value: 'all', label: managed ? 'Granted namespaces' : 'All namespaces', detail: managed ? 'Namespaces this connection can observe' : 'Everything in this cluster' }, ...(overview?.namespaces || []).map((item) => ({ value: item.name, label: item.name, detail: `${item.workloads} workloads / ${item.pods} pods` }))]
  const connectionType = (item) => item.project_group_id ? 'Dedicated'
    : item.id === 'bundled-local-k3s' ? 'Bundled' : localControls && isLocalCluster(item.id) ? 'Local' : titleCase(item.ownership_class || 'external')
  const detection = cluster?.connection_capabilities?.distribution_detection
  const lifecycle = cluster?.managed_lifecycle
  const count = cluster?.node_count ?? overview?.summary.nodes.total ?? 0

  return <Card tone="raised" className="space-y-3 p-4">
    <div className="grid gap-3 sm:grid-cols-[minmax(0,1.15fr)_minmax(0,1fr)_auto] sm:items-end">
      <SelectField label="Cluster" value={selectedId} onChange={onSelect} options={clusters.map((item) => ({ value: item.id, label: item.name, detail: `${connectionType(item)} / ${item.distribution || item.provider} / ${item.kubernetes_version || 'Version unknown'}` }))} />
      <SelectField label="Namespace" value={namespace} onChange={onNamespace} options={namespaceOptions} />
      <div role="group" aria-label="Cluster actions" className="flex items-center gap-1">
        {!publicDemo && <Button variant="ghost" size="sm" className="min-h-10 w-10 p-0" aria-label="Test connection" title="Test connection" loading={testing} onClick={onTest}>
          {!testing && <PlugZap className="size-4" aria-hidden="true" />}
        </Button>}
        <Button variant="ghost" size="sm" className="min-h-10 w-10 p-0" aria-label="Refresh" title="Refresh resources" loading={refreshing} onClick={onRefresh}>
          {!refreshing && <RefreshCw className="size-4" aria-hidden="true" />}
        </Button>
        {!publicDemo && !cluster?.project_group_id && !(localControls && isLocalCluster(cluster?.id)) && <Button variant="ghost" size="sm" className="min-h-10 w-10 p-0" disabled={managed} aria-label="Disconnect"
          title={managed ? 'Managed clusters require backup and the reviewed uninstall lifecycle.' : 'Disconnect cluster'} onClick={onDisconnect}>
          <Unplug className="size-4" aria-hidden="true" />
        </Button>}
      </div>
    </div>
    <div className="flex flex-wrap items-center gap-x-3 gap-y-1 border-t pt-2">
      <Status value={cluster?.status || 'not_tested'} />
      {cluster && <span className="text-xs text-muted">{connectionType(cluster)} / {cluster.distribution || 'generic'}</span>}
      <span className="font-mono text-xs font-medium">{cluster?.kubernetes_version || 'Version unknown'}</span>
      <span className="text-xs text-muted">{count} {count === 1 ? 'node' : 'nodes'}</span>
      {lifecycle && <>
        <span className="text-xs text-muted">Lifecycle {titleCase(lifecycle.status).toLowerCase()}</span>
        <span className={cn('text-xs font-medium', lifecycle.last_backup_at ? 'text-muted' : 'text-warning')}>{lifecycle.last_backup_at ? 'Backup recorded' : 'Backup required'}</span>
      </>}
      {cluster && <details className="group text-xs text-muted open:w-full">
        <summary className="inline-flex min-h-7 cursor-pointer items-center gap-1 rounded px-1 hover:text-foreground"><ChevronDown className="size-3.5 group-open:rotate-180" aria-hidden="true" />Connection details</summary>
        <dl className="mt-1 grid gap-x-4 gap-y-1 break-words sm:grid-cols-[auto_minmax(0,1fr)]">
          <dt className="font-semibold">API endpoint</dt><dd>{cluster.server_url || 'Stored in kubeconfig'}</dd>
          <dt className="font-semibold">Last checked</dt><dd>{cluster.last_checked_at ? formatTime(cluster.last_checked_at) : 'Never'}</dd>
          {detection?.source && <><dt className="font-semibold">Distribution evidence</dt><dd>{detection.confidence === 'strong' ? 'Observed' : titleCase(detection.confidence)} / {titleCase(detection.source)}</dd></>}
          {lifecycle?.last_backup_at && <><dt className="font-semibold">Last backup</dt><dd>{formatTime(lifecycle.last_backup_at)}</dd></>}
        </dl>
      </details>}
    </div>
  </Card>
}

function ClusterWorkspace({ data, cluster, onReviewMetrics, onInspectPod }) {
  const pods = data.summary.pods
  const deployments = data.summary.deployments
  const nodes = data.summary.nodes
  return <div className="grid gap-4 xl:grid-cols-[minmax(0,1.45fr)_minmax(20rem,0.55fr)]">
    {data.observation_scope?.unavailable_namespaces.length > 0 && <div role="status" className="rounded-[var(--radius-md)] border bg-warning-soft p-4 text-sm text-warning xl:col-span-2">
      <p className="font-semibold">Some granted namespaces could not be observed</p>
      <p className="mt-1 break-words">{data.observation_scope.unavailable_namespaces.join(', ')}</p>
    </div>}
    <div className="grid min-w-0 gap-4">
      <Card className="overflow-hidden p-0">
        <div className="grid gap-6 p-5 2xl:grid-cols-[minmax(20rem,1fr)_auto] 2xl:items-center">
          <div>
            <div className="flex flex-wrap items-center gap-2"><Status value={data.issues.some((issue) => issue.severity === 'critical') ? 'error' : data.issues.some((issue) => issue.severity === 'warning') ? 'manual_action_required' : 'healthy'} /><span className="font-mono text-xs text-muted">observed {formatTime(data.observed_at)}</span></div>
            <h2 className="mt-4 text-2xl font-semibold tracking-tight">{pods.ready} of {pods.total} pods are ready</h2>
            <p className="mt-2 max-w-[60ch] text-sm leading-6 text-muted">Pods are the running units behind your applications. One unhealthy pod does not always mean an outage, but it should have an explanation.</p>
          </div>
          <div className="flex flex-wrap gap-5 sm:flex-nowrap">
            <GaugeRing label="Pods" value={pods.ready} total={pods.total} detail={`${pods.warning} need attention`} />
            <GaugeRing label="Deployments" value={deployments.ready} total={deployments.total} detail="rolling workloads" />
            <GaugeRing label="Nodes" value={nodes.ready} total={nodes.total} detail="cluster machines" />
          </div>
        </div>
        <ResourceStrip summary={data.summary} />
      </Card>

      <TopologyPanel data={data} cluster={cluster} />
      <WorkloadTable workloads={data.workloads} />
      <ReplicaPlacementPanel nodes={data.nodes || []} pods={data.pods || []} onInspect={onInspectPod} />
    </div>

    <aside className="grid content-start gap-4">
      <CapacityPanel capacity={data.capacity} />
      <ScalingCapabilityPanel capabilities={data.capabilities} autoscalers={data.autoscalers || []} onReviewMetrics={onReviewMetrics} />
      <IssuesPanel issues={data.issues} />
      <KubernetesGuide />
    </aside>
  </div>
}

function GaugeRing({ label, value, total, detail }) {
  const percent = total ? Math.round((value / total) * 100) : 0
  return <div className="flex items-center gap-3">
    <div className="relative grid size-16 place-items-center" role="img" aria-label={`${label}: ${value} of ${total} ready`}>
      <svg viewBox="0 0 36 36" className="absolute inset-0 size-full -rotate-90" aria-hidden="true"><circle cx="18" cy="18" r="15.5" fill="none" stroke="var(--surface-inset)" strokeWidth="3" /><circle cx="18" cy="18" r="15.5" fill="none" stroke="var(--success)" strokeWidth="3" strokeLinecap="round" pathLength="100" strokeDasharray={`${percent} 100`} /></svg>
      <span className="font-mono text-lg font-semibold tabular">{value}</span>
    </div>
    <div><p className="text-xs font-semibold">{label}</p><p className="mt-1 max-w-24 text-[0.6875rem] leading-4 text-muted">{detail}</p></div>
  </div>
}

function ResourceStrip({ summary }) {
  const items = [
    ['StatefulSets', summary.statefulsets, Database],
    ['DaemonSets', summary.daemonsets, Network],
    ['Services', summary.services, Route],
    ['Jobs', summary.jobs, TerminalSquare],
  ]
  return <div className="grid grid-cols-2 border-t bg-surface-inset sm:grid-cols-4">{items.map(([label, value, Icon]) => <div key={label} className="flex items-center gap-3 border-r border-b px-4 py-3 last:border-r-0 sm:border-b-0"><Icon className="size-4 text-muted" aria-hidden="true" /><div><p className="font-mono text-base font-semibold tabular">{value}</p><p className="text-[0.6875rem] text-muted">{label}</p></div></div>)}</div>
}

function TopologyPanel({ data, cluster }) {
  return <Card className="p-0 overflow-hidden">
    <div className="flex flex-wrap items-start justify-between gap-3 border-b px-5 py-4"><div><div className="flex items-center gap-2"><Workflow className="size-4 text-accent" aria-hidden="true" /><h2 className="font-semibold">Resource flow</h2></div><p className="mt-1 text-xs text-muted">A plain-language map of how traffic reaches running application units.</p></div><div className="flex items-center gap-3"><span className="font-mono text-[0.6875rem] text-muted">{cluster?.name}</span><Link to="/topology" className="inline-flex min-h-[var(--control-sm)] items-center rounded-[var(--radius-sm)] border border-border-strong bg-surface-raised px-3 text-xs font-semibold hover:bg-surface-muted">Open topology</Link></div></div>
    <div className="scroll-cue overflow-x-auto p-5">
      <div className="grid min-w-[42rem] grid-cols-[1fr_auto_1fr_auto_1fr_auto_1fr] items-center gap-3">
        <FlowStage icon={Network} label="Incoming traffic" detail="Routes and gateways" />
        <FlowArrow />
        <FlowStage icon={Route} label={`${data.summary.services} Services`} detail="Stable internal addresses" />
        <FlowArrow />
        <FlowStage icon={Layers3} label={`${data.summary.deployments.total + data.summary.statefulsets} workloads`} detail="Desired application state" />
        <FlowArrow />
        <FlowStage icon={Boxes} label={`${data.summary.pods.total} Pods`} detail="Running application units" />
      </div>
    </div>
    <div className="border-t bg-surface-inset px-5 py-4"><p className="mb-3 font-mono text-[0.625rem] font-semibold uppercase tracking-[0.1em] text-muted">Namespaces</p><div className="grid gap-2 sm:grid-cols-2 lg:grid-cols-3">{data.namespaces.map((item) => <div key={item.name} className="rounded-[var(--radius-sm)] border bg-surface px-3 py-2"><p className="truncate font-mono text-xs font-semibold">{item.name}</p><p className="mt-1 text-[0.6875rem] text-muted">{item.workloads} workloads · {item.services} services · {item.pods} pods</p></div>)}</div></div>
  </Card>
}

function FlowStage({ icon: Icon, label, detail }) {
  return <div className="rounded-[var(--radius-md)] border bg-surface-raised p-4"><span className="grid size-9 place-items-center rounded-[var(--radius-sm)] bg-accent-soft text-accent"><Icon className="size-4" aria-hidden="true" /></span><p className="mt-3 text-sm font-semibold">{label}</p><p className="mt-1 text-xs text-muted">{detail}</p></div>
}

function FlowArrow() {
  return <div className="flex items-center" aria-hidden="true"><span className="h-px w-6 bg-border-strong" /><span className="size-2 rotate-45 border-r border-t border-border-strong" /></div>
}

function WorkloadTable({ workloads }) {
  return <Card className="overflow-hidden p-0">
    <div className="flex items-center justify-between gap-3 border-b px-5 py-4"><div><h2 className="font-semibold">Workloads</h2><p className="mt-1 text-xs text-muted">Deployments roll out stateless services. StatefulSets keep stable identities for databases and queues.</p></div><span className="font-mono text-xs text-muted">{workloads.length} shown</span></div>
    <div className="scroll-cue overflow-x-auto"><table className="w-full min-w-[38rem] text-left"><thead className="bg-surface-inset font-mono text-[0.625rem] uppercase tracking-[0.1em] text-muted"><tr><th className="px-4 py-3">Workload</th><th className="px-4 py-3">Namespace</th><th className="px-4 py-3">Ready</th><th className="px-4 py-3">State</th></tr></thead><tbody className="divide-y">{workloads.map((workload) => <tr key={`${workload.namespace}-${workload.kind}-${workload.name}`} className="text-xs hover:bg-surface-muted/60"><td className="px-4 py-3"><p className="font-mono font-semibold">{workload.name}</p><p className="mt-1 text-[0.6875rem] text-muted">{workload.kind}</p></td><td className="px-4 py-3 font-mono text-muted">{workload.namespace}</td><td className="px-4 py-3"><div className="flex items-center gap-3"><span className="font-mono font-semibold tabular">{workload.ready}/{workload.desired}</span><span className="h-1.5 w-20 overflow-hidden rounded-full bg-surface-inset"><span className={cn('block h-full rounded-full', workload.status === 'healthy' ? 'bg-success' : 'bg-warning')} style={{ width: `${workload.desired ? Math.min(100, (workload.ready / workload.desired) * 100) : 0}%` }} /></span></div></td><td className="px-4 py-3"><Status value={workload.status === 'healthy' ? 'healthy' : 'manual_action_required'} /></td></tr>)}</tbody></table></div>
  </Card>
}

function ReplicaPlacementPanel({ nodes, pods, onInspect }) {
  if (!nodes.length && !pods.length) return null
  const readyNodes = nodes.filter((node) => node.ready).length
  const assignedNodes = new Set(pods.map((pod) => pod.node).filter(Boolean)).size
  const warning = readyNodes <= 1 && pods.length > 1
  return <Card className="overflow-hidden p-0">
    <div className="flex flex-wrap items-start justify-between gap-3 border-b px-5 py-4"><div><div className="flex items-center gap-2"><Boxes className="size-4 text-accent" aria-hidden="true" /><h2 className="font-semibold">Replica placement</h2></div><p className="mt-1 text-xs leading-5 text-muted">See the scheduler node for every observed pod. Replica count and host-failure coverage are different controls.</p></div><span className="font-mono text-xs text-muted">{assignedNodes} used / {readyNodes} ready nodes</span></div>
    <div className={cn('border-b px-5 py-3 text-xs', warning ? 'bg-warning-soft text-warning' : 'bg-info-soft text-info')}><p className="font-semibold">{warning ? 'Replicas share one host failure domain' : `${assignedNodes} scheduler nodes currently carry these pods`}</p><p className="mt-1 leading-5">{warning ? 'Extra replicas can improve rollout safety and throughput, but this application still stops if that node fails.' : 'DEPLj prefers replicated stateless pods on different hostnames. ScheduleAnyway keeps one-node clusters usable when no second node exists.'}</p></div>
    {nodes.length > 0 && <div className="grid gap-2 border-b bg-surface-inset p-4 sm:grid-cols-2 lg:grid-cols-3">{nodes.map((node) => <article key={node.name} className="rounded-[var(--radius-sm)] border bg-surface px-3 py-3"><div className="flex items-center justify-between gap-2"><p className="truncate font-mono text-xs font-semibold">{node.name}</p><Status value={node.ready ? 'healthy' : 'warning'} /></div><p className="mt-2 text-[0.6875rem] text-muted">{node.pods} pods · {node.architecture || 'unknown architecture'} · {node.operating_system || 'unknown OS'}</p><p className="mt-1 truncate font-mono text-[0.625rem] text-muted">{node.internal_ip || 'address unavailable'} · {node.kubelet_version || 'version unavailable'}</p></article>)}</div>}
    {pods.length > 0 && <div className="scroll-cue overflow-x-auto"><table className="w-full min-w-[50rem] text-left"><thead className="bg-surface-inset font-mono text-[0.625rem] uppercase tracking-[0.1em] text-muted"><tr><th className="px-4 py-3">Pod</th><th className="px-4 py-3">Workload</th><th className="px-4 py-3">Node</th><th className="px-4 py-3">State</th><th className="px-4 py-3"><span className="sr-only">Inspect</span></th></tr></thead><tbody className="divide-y">{pods.map((pod) => <tr key={`${pod.namespace}/${pod.name}`} className="text-xs hover:bg-surface-muted/60"><td className="px-4 py-3"><p className="font-mono font-semibold">{pod.name}</p><p className="mt-1 font-mono text-[0.625rem] text-muted">{pod.namespace}</p></td><td className="px-4 py-3"><p className="font-mono text-foreground">{pod.workload}</p><p className="mt-1 text-[0.625rem] text-muted">{pod.workload_kind}</p></td><td className="px-4 py-3 font-mono text-muted">{pod.node || 'Pending'}</td><td className="px-4 py-3"><Status value={pod.ready ? 'healthy' : 'warning'} /><p className="mt-1 text-[0.625rem] text-muted">{pod.phase}</p></td><td className="px-4 py-3 text-right"><Button variant="ghost" size="sm" onClick={() => onInspect(pod)}><TerminalSquare className="size-3.5" aria-hidden="true" />Inspect logs</Button></td></tr>)}</tbody></table></div>}
  </Card>
}

function CapacityPanel({ capacity }) {
  return <Card tone="raised"><div className="flex items-center gap-2"><Gauge className="size-4 text-accent" aria-hidden="true" /><h2 className="font-semibold">Cluster capacity</h2></div>{capacity.metrics_available ? <div className="mt-5 grid gap-5"><CapacityMeter icon={Cpu} label="CPU in use" value={capacity.cpu_percent} /><CapacityMeter icon={MemoryStick} label="Memory in use" value={capacity.memory_percent} /></div> : <div className="mt-5 rounded-[var(--radius-sm)] bg-surface-inset p-4"><p className="text-sm font-semibold">Usage metrics are not connected</p><p className="mt-2 text-xs leading-5 text-muted">{capacity.detail}. Workload health still works without it.</p></div>}</Card>
}

function ScalingCapabilityPanel({ capabilities, autoscalers, onReviewMetrics }) {
  const automatic = Boolean(capabilities?.automatic_scaling)
  return <Card tone="raised"><div className="flex items-start justify-between gap-3"><div className="flex items-center gap-2"><Gauge className={cn('size-4', automatic ? 'text-success' : 'text-warning')} aria-hidden="true" /><h2 className="font-semibold">Automatic scaling</h2></div><Status value={automatic ? 'ready' : 'not_configured'} /></div><p className="mt-3 text-xs leading-5 text-muted">{capabilities?.detail || 'Resource metrics capability has not been observed yet.'}</p>{autoscalers.length > 0 ? <div className="mt-4 grid gap-2">{autoscalers.map((autoscaler) => <div key={`${autoscaler.namespace}/${autoscaler.name}`} className="rounded-[var(--radius-sm)] border bg-surface px-3 py-3"><div className="flex items-center justify-between gap-3"><div className="min-w-0"><p className="truncate font-mono text-xs font-semibold">{autoscaler.name}</p><p className="mt-1 text-[0.6875rem] text-muted">{autoscaler.current_replicas} current · {autoscaler.desired_replicas} desired · range {autoscaler.min_replicas} to {autoscaler.max_replicas}</p></div><Status value={autoscaler.metrics_available && autoscaler.scaling_active ? 'healthy' : 'warning'} /></div><div className="mt-3 flex flex-wrap gap-2">{autoscaler.metrics.map((metric) => <span key={metric.name} className="rounded-full bg-surface-inset px-2 py-1 font-mono text-[0.625rem] text-muted">{metric.name.toUpperCase()} {metric.current_utilization ?? 'unavailable'}% / {metric.target_utilization}%</span>)}</div></div>)}</div> : <div className="mt-4 rounded-[var(--radius-sm)] bg-surface-inset p-3"><p className="text-xs font-semibold">No automatic components observed</p><p className="mt-1 text-[0.6875rem] leading-5 text-muted">Fixed and single-instance workloads continue to operate without the metrics API.</p></div>}{!automatic && <Button variant="secondary" size="sm" className="mt-4 w-full" onClick={onReviewMetrics}>Review Metrics Server plan</Button>}</Card>
}

function MetricsServerPlanDialog({ open, onClose, query }) {
  const [copied, setCopied] = useState(false)
  const plan = query.data
  async function copyPlan() { await navigator.clipboard.writeText(plan.steps.join('\n')); setCopied(true); window.setTimeout(() => setCopied(false), 1600) }
  return <Dialog open={open} onClose={onClose} title="Review Metrics Server setup" description="External clusters are never changed silently. Verify the pinned artifact and inspect the diff before choosing to run anything." size="lg" actions={<><Button variant="secondary" onClick={onClose}>Close</Button><Button disabled={!plan?.compatible || !plan.steps.length} onClick={copyPlan}>{copied ? <Check className="size-4" aria-hidden="true" /> : <Copy className="size-4" aria-hidden="true" />}{copied ? 'Copied plan' : 'Copy reviewed commands'}</Button></>}>
    {query.isLoading ? <LoadingState label="Selecting a compatible release" /> : query.error ? <ErrorState error={query.error} retry={query.refetch} /> : plan && <div className="grid gap-4"><div className={cn('rounded-[var(--radius-md)] border p-4', plan.compatible ? 'bg-info-soft text-info' : 'bg-warning-soft text-warning')}><div className="flex flex-wrap items-center justify-between gap-2"><p className="text-sm font-semibold">{plan.compatible ? `${plan.release.version} selected for ${plan.kubernetes_version}` : 'No reviewed release available'}</p><span className="font-mono text-[0.6875rem] uppercase tracking-[0.08em]">external cluster</span></div><p className="mt-2 text-xs leading-5">{plan.detail}</p></div>{plan.compatible && <><dl className="grid gap-3 rounded-[var(--radius-md)] border bg-surface-inset p-4 text-xs sm:grid-cols-2"><div><dt className="text-muted">Manifest</dt><dd className="mt-1 break-all font-mono">{plan.release.manifest_url}</dd></div><div><dt className="text-muted">SHA-256</dt><dd className="mt-1 break-all font-mono">{plan.release.sha256}</dd></div></dl><ol className="grid gap-2">{plan.steps.map((command, index) => <li key={command} className="grid grid-cols-[1.5rem_minmax(0,1fr)] gap-2 rounded-[var(--radius-sm)] border bg-surface px-3 py-3"><span className="font-mono text-xs font-semibold text-accent">{index + 1}</span><code className="scroll-cue overflow-x-auto whitespace-nowrap font-mono text-[0.6875rem]">{command}</code></li>)}</ol><p className="text-xs leading-5 text-muted">The apply step uses a dedicated field manager and does not use force-conflicts. Stop if the diff includes resources you do not expect.</p></>}</div>}
  </Dialog>
}

function CapacityMeter({ icon: Icon, label, value }) {
  const tone = value >= 90 ? 'bg-danger' : value >= 75 ? 'bg-warning' : 'bg-success'
  return <div><div className="flex items-center justify-between gap-3 text-xs"><span className="flex items-center gap-2 font-semibold"><Icon className="size-3.5 text-muted" aria-hidden="true" />{label}</span><span className="font-mono font-semibold tabular">{Number(value).toFixed(0)}%</span></div><div className="mt-2 h-2 overflow-hidden rounded-full bg-surface-inset"><span className={cn('block h-full rounded-full', tone)} style={{ width: `${Math.min(100, value)}%` }} /></div></div>
}

function IssuesPanel({ issues }) {
  return <Card className="p-0 overflow-hidden"><div className="flex items-center justify-between border-b px-5 py-4"><div className="flex items-center gap-2"><AlertTriangle className={cn('size-4', issues.length ? 'text-warning' : 'text-success')} aria-hidden="true" /><h2 className="font-semibold">Needs attention</h2></div><span className="font-mono text-xs text-muted">{issues.length}</span></div>{issues.length ? <div className="divide-y">{issues.map((issue) => <article key={`${issue.resource}-${issue.title}`} className="p-4"><div className="flex items-start gap-3"><span className={cn('mt-1 size-2 shrink-0 rounded-full', issue.severity === 'critical' ? 'bg-danger' : issue.severity === 'warning' ? 'bg-warning' : 'bg-info')} aria-hidden="true" /><div><h3 className="text-sm font-semibold">{issue.title}</h3><p className="mt-1 font-mono text-[0.6875rem] text-muted">{issue.resource}</p><p className="mt-2 text-xs leading-5 text-muted">{issue.detail}</p><p className="mt-2 flex items-center gap-1.5 text-xs font-semibold text-foreground"><CheckCircle2 className="size-3.5 text-accent" aria-hidden="true" />Next: {issue.action}</p></div></div></article>)}</div> : <div className="p-5"><CheckCircle2 className="size-5 text-success" aria-hidden="true" /><p className="mt-3 text-sm font-semibold">No active cluster issues</p><p className="mt-1 text-xs leading-5 text-muted">Every observed node, pod and workload matches its requested state.</p></div>}</Card>
}

function KubernetesGuide() {
  return <Card tone="inset"><div className="flex items-center gap-2"><ShieldCheck className="size-4 text-accent" aria-hidden="true" /><h2 className="font-semibold">What these words mean</h2></div><dl className="mt-4 grid gap-4 text-xs"><GuideTerm term="Pod" detail="One running copy of part of your application." /><GuideTerm term="Node" detail="One scheduler machine. Several replicas on the same node still share its failure." /><GuideTerm term="Deployment" detail="Keeps the requested number of replaceable pods running." /><GuideTerm term="StatefulSet" detail="Keeps a stable name and disk for a database or queue." /><GuideTerm term="Namespace" detail="A boundary that groups related application resources." /></dl><a href="https://docs.k3s.io/" target="_blank" rel="noreferrer" className="mt-5 inline-flex min-h-[var(--control-sm)] items-center gap-2 text-xs font-semibold text-accent-strong hover:underline">Open k3s documentation <ExternalLink className="size-3.5" aria-hidden="true" /></a></Card>
}

function GuideTerm({ term, detail }) {
  return <div><dt className="font-mono font-semibold text-foreground">{term}</dt><dd className="mt-1 leading-5 text-muted">{detail}</dd></div>
}

function ManagedHostDialog({ open, initialAddress, onClose, onRegistered }) {
  const status = useQuery({ queryKey: ['managed-host-status'], queryFn: queries.managedHostStatus, enabled: open, retry: false })
  const [form, setForm] = useState({ name: 'Home k3s', node_name: 'deplj-home', advertise_address: initialAddress || '192.168.1.30' })
  const [clusterId] = useState(() => crypto.randomUUID())
  const [installConfirmation, setInstallConfirmation] = useState('')
  const prepare = useMutation({
    mutationFn: async () => {
      const preflight = await queries.managedHostPreflight()
      if (!preflight.ready) return { preflight, plan: null }
      const plan = await api('/managed-host/plan', { method: 'POST', body: { node_name: form.node_name, advertise_address: form.advertise_address } })
      return { preflight, plan }
    },
    onSuccess: () => { setInstallConfirmation(''); install.reset(); verify.reset(); register.reset() },
  })
  const install = useMutation({ mutationFn: () => api('/managed-host/execute', { method: 'POST', body: { node_name: form.node_name, advertise_address: form.advertise_address, plan_id: prepare.data.plan.plan_id, confirmation: installConfirmation } }) })
  const verify = useMutation({ mutationFn: () => api('/managed-host/verify', { method: 'POST', body: { operation_id: install.data.operation_id, plan_id: prepare.data.plan.plan_id, confirmation: `verify:${install.data.operation_id}:${prepare.data.plan.plan_id}` } }) })
  const register = useMutation({
    mutationFn: () => api('/managed-host/register', { method: 'POST', body: { cluster_id: clusterId, name: form.name, operation_id: install.data.operation_id, plan_id: prepare.data.plan.plan_id, advertise_address: form.advertise_address, confirmation: `register:${install.data.operation_id}:${prepare.data.plan.plan_id}:${clusterId}` } }),
    onSuccess: (data) => onRegistered(data.id),
  })
  const plan = prepare.data?.plan
  const expectedConfirmation = plan ? `install:${plan.plan_id}` : ''
  const steps = [
    { label: 'Host check', detail: prepare.data ? prepare.data.preflight.ready ? 'Ready' : 'Blocked' : 'Not run', done: Boolean(prepare.data?.preflight.ready) },
    { label: 'Reviewed plan', detail: plan ? plan.plan_id.slice(0, 10) : 'Pending', done: Boolean(plan) },
    { label: 'Install service', detail: install.data?.phase || 'Pending', done: Boolean(install.data) },
    { label: 'Acceptance', detail: verify.data?.phase || 'Pending', done: Boolean(verify.data) },
    { label: 'Registration', detail: register.data ? 'Managed and healthy' : 'Pending', done: Boolean(register.data) },
  ]
  const error = prepare.error || install.error || verify.error || register.error

  return <Dialog open={open} onClose={onClose} title="Install a DEPLj-managed local cluster" description="Development preview for hosts with the Full helper attached. Review each host change, verify the cluster with a disposable workload, then register scoped credentials." size="xl" actions={<Button variant="secondary" onClick={onClose}>{register.data ? 'Done' : 'Close'}</Button>}>
    <div className="grid gap-5">
      <ol className="grid gap-2 sm:grid-cols-5" aria-label="Managed cluster setup progress">{steps.map((step, index) => <li key={step.label} className={cn('rounded-[var(--radius-sm)] border p-3 transition-colors', step.done ? 'bg-success-soft text-success' : index === steps.findIndex((item) => !item.done) ? 'border-accent bg-accent-soft text-accent-strong' : 'bg-surface-inset text-muted')} aria-current={!step.done && index === steps.findIndex((item) => !item.done) ? 'step' : undefined}><div className="flex items-center gap-2"><span className="grid size-5 shrink-0 place-items-center rounded-full border font-mono text-[0.625rem] font-semibold">{step.done ? <Check className="size-3" aria-hidden="true" /> : index + 1}</span><span className="text-xs font-semibold">{step.label}</span></div><p className="mt-2 truncate font-mono text-[0.625rem] opacity-80">{step.detail}</p></li>)}</ol>

      {status.isLoading ? <LoadingState label="Checking the host helper" /> : status.error ? <ErrorState error={status.error} retry={status.refetch} /> : !status.data?.available ? <div className="rounded-[var(--radius-md)] border bg-warning-soft p-5 text-warning" role="status"><div className="flex items-start gap-3"><AlertTriangle className="mt-0.5 size-5 shrink-0" aria-hidden="true" /><div><h3 className="font-semibold">DEPLj Full is not attached to this control plane</h3><p className="mt-2 text-sm leading-6">{status.data?.detail}</p><p className="mt-2 text-xs leading-5">You can still connect an existing cluster. Installing local k3s requires the root-owned helper socket and an authorized unprivileged DEPLj worker UID.</p></div></div></div> : <>
        <div className="grid gap-4 rounded-[var(--radius-md)] border bg-surface-inset p-4 lg:grid-cols-3"><Input label="Cluster name" value={form.name} onChange={(event) => setForm({ ...form, name: event.target.value })} disabled={Boolean(install.data)} /><Input label="Node name" value={form.node_name} onChange={(event) => setForm({ ...form, node_name: event.target.value })} hint="Lowercase DNS label" disabled={Boolean(install.data)} /><Input label="Advertise IPv4 address" value={form.advertise_address} onChange={(event) => setForm({ ...form, advertise_address: event.target.value })} hint="Reachable from the control plane" disabled={Boolean(install.data)} /></div>

        {!plan && <Card tone="raised" className="grid gap-4 p-5 md:grid-cols-[minmax(0,1fr)_auto] md:items-center"><div><div className="flex items-center gap-2"><ShieldCheck className="size-5 text-accent" aria-hidden="true" /><h3 className="font-semibold">Start with evidence</h3></div><p className="mt-2 max-w-[68ch] text-sm leading-6 text-muted">DEPLj checks the operating system, cgroups, CPU, memory, disk, DNS, required commands, occupied ports, and conflicting Kubernetes installations before producing a plan.</p></div><Button loading={prepare.isPending} disabled={!form.name || !form.node_name || !form.advertise_address} onClick={() => prepare.mutate()}>{prepare.data ? 'Check host again' : 'Check host and build plan'}</Button></Card>}

        {prepare.data && <div className="grid gap-4 lg:grid-cols-[minmax(0,0.8fr)_minmax(0,1.2fr)]"><Card className="p-0 overflow-hidden"><div className="border-b px-4 py-3"><h3 className="text-sm font-semibold">Preflight evidence</h3><p className="mt-1 text-xs text-muted">{prepare.data.preflight.checks.length} checks from the target host</p></div><ul className="max-h-80 divide-y overflow-auto">{prepare.data.preflight.checks.map((check) => <li key={check.id} className="flex items-start gap-3 px-4 py-3"><span className={cn('mt-1 size-2 shrink-0 rounded-full', check.status === 'pass' ? 'bg-success' : check.status === 'warning' ? 'bg-warning' : 'bg-danger')} aria-hidden="true" /><div><p className="text-xs font-semibold">{check.label}</p><p className="mt-1 text-[0.6875rem] leading-5 text-muted">{check.detail}</p>{check.remediation && <p className="mt-1 text-[0.6875rem] leading-5 text-warning">{check.remediation}</p>}</div></li>)}</ul></Card>{plan ? <Card tone="raised"><div className="flex flex-wrap items-start justify-between gap-3"><div><p className="font-mono text-[0.625rem] font-semibold uppercase tracking-[0.1em] text-accent">Pinned target</p><h3 className="mt-2 text-xl font-semibold">k3s {plan.target.version}</h3><p className="mt-1 break-all font-mono text-[0.6875rem] text-muted">{plan.target.sha256}</p></div><Status value={plan.ready ? 'ready' : 'blocked'} /></div><div className="mt-5 grid gap-2">{plan.actions.map((action, index) => <div key={`${action.type}-${index}`} className="flex min-w-0 items-center justify-between gap-3 rounded-[var(--radius-sm)] bg-surface-inset px-3 py-2.5"><span className="shrink-0 font-mono text-[0.6875rem] font-semibold">{titleCase(action.type)}</span><span className="min-w-0 truncate text-right text-[0.6875rem] text-muted">{action.destination || action.path || action.unit}</span></div>)}</div>{!install.data && <div className="mt-5 border-t pt-5"><Input label="Type the exact install confirmation" value={installConfirmation} onChange={(event) => setInstallConfirmation(event.target.value)} hint={expectedConfirmation} /><Button className="mt-3 w-full" loading={install.isPending} disabled={!plan.ready || installConfirmation !== expectedConfirmation} onClick={() => install.mutate()}><TerminalSquare className="size-4" aria-hidden="true" />Install the reviewed service</Button></div>}</Card> : <Card tone="inset"><AlertTriangle className="size-5 text-warning" aria-hidden="true" /><h3 className="mt-3 font-semibold">Host changes are blocked</h3><p className="mt-2 text-sm leading-6 text-muted">Required checks did not pass. Resolve the highlighted evidence, then run the host check again. No install plan was produced and nothing was changed.</p></Card>}</div>}

        {install.data && !verify.data && <Card tone="raised" className="grid gap-4 p-5 md:grid-cols-[minmax(0,1fr)_auto] md:items-center"><div><div className="flex items-center gap-2"><Workflow className="size-5 text-accent" aria-hidden="true" /><h3 className="font-semibold">K3s start requested</h3></div><p className="mt-2 text-sm leading-6 text-muted">Operation <span className="font-mono text-foreground">{install.data.operation_id}</span> is journaled. The next probe creates and removes a disposable namespace to verify API, node, DNS, storage, scheduling, and resource metrics.</p></div><Button loading={verify.isPending} onClick={() => verify.mutate()}>Run acceptance probes</Button></Card>}

        {verify.data && !register.data && <Card tone="raised" className="grid gap-4 p-5 md:grid-cols-[minmax(0,1fr)_auto] md:items-center"><div><div className="flex items-center gap-2"><CheckCircle2 className="size-5 text-success" aria-hidden="true" /><h3 className="font-semibold">Cluster contract verified</h3></div><p className="mt-2 text-sm leading-6 text-muted">{verify.data.checks.length} checks passed. DEPLj will now issue scoped credentials, encrypt them in the vault, close the host journal, and claim managed ownership.</p><div className="mt-3 flex flex-wrap gap-2">{verify.data.checks.map((check) => <span key={check} className="rounded-full bg-success-soft px-2 py-1 font-mono text-[0.625rem] text-success">{titleCase(check)}</span>)}</div></div><Button loading={register.isPending} onClick={() => register.mutate()}>Encrypt and register</Button></Card>}

        {register.data && <div className="rounded-[var(--radius-md)] border bg-success-soft p-5 text-success" role="status"><div className="flex items-start gap-3"><CheckCircle2 className="mt-0.5 size-5 shrink-0" aria-hidden="true" /><div><h3 className="font-semibold">Managed cluster is ready</h3><p className="mt-2 text-sm leading-6">{form.name} is registered with encrypted scoped credentials. Project namespaces still require an explicit grant before application placement.</p><p className="mt-2 font-mono text-xs">{register.data.id}</p></div></div></div>}
      </>}
      {error && <ErrorState error={error} />}
    </div>
  </Dialog>
}

function ConnectClusterDialog({ open, onClose, method, setMethod, form, setForm, save }) {
  const formId = useId()
  const canConnect = Boolean(form.name.trim() && form.kubeconfig.trim()) && !save.isPending
  const dismiss = () => { if (!save.isPending) onClose() }
  return <Dialog open={open} onClose={dismiss} title="Connect a Kubernetes control plane" description="Connect a running cluster using its kubeconfig. DEPLj encrypts the connection credential." size="lg" actions={<><Button type="button" variant="secondary" onClick={dismiss} disabled={save.isPending}>Cancel</Button><Button type="submit" form={formId} loading={save.isPending} disabled={!canConnect}>Validate and connect</Button></>}>
    <form id={formId} onSubmit={(event) => { event.preventDefault(); if (canConnect) save.mutate() }}>
      <fieldset disabled={save.isPending} className="grid min-w-0 gap-4">
        <fieldset className="grid min-w-0 grid-cols-2 gap-2">
          <legend className="sr-only">Cluster connection method</legend>
          {[['k3s', 'Connect k3s'], ['generic', 'Existing cluster']].map(([value, label]) => (
            <label key={value} className={cn('relative flex min-h-11 items-center justify-between gap-2 rounded-[var(--radius-sm)] border px-3 text-sm font-semibold has-focus-visible:outline-2 has-focus-visible:outline-offset-2 has-focus-visible:outline-[var(--focus)]', method === value ? 'border-accent bg-accent-soft text-accent-strong' : 'bg-surface hover:bg-surface-muted')}>
              <input type="radio" name="cluster-method" value={value} checked={method === value}
                className="absolute inset-0 size-full cursor-pointer opacity-0" onChange={() => {
                  setMethod(value)
                  setForm((current) => ({ ...current, provider: 'kubernetes', distribution: value }))
                }} />
              {label}{method === value && <Check className="size-4 shrink-0" aria-hidden="true" />}
            </label>
          ))}
        </fieldset>
        {method === 'k3s' && <details className="rounded-[var(--radius-sm)] border bg-surface-inset">
          <summary className="cursor-pointer rounded-[var(--radius-sm)] px-3 py-2.5 text-sm font-semibold">Need to install k3s first?</summary>
          <K3sGuide />
        </details>}
        <div className="grid items-start gap-4 sm:grid-cols-2">
          <Input label="Cluster name" value={form.name} onChange={(event) => setForm({ ...form, name: event.target.value })} />
          <Input label="Kubeconfig context" placeholder="Use current-context" value={form.context_name} onChange={(event) => setForm({ ...form, context_name: event.target.value })} hint="Leave blank to use current-context." />
          <Input label="Default namespace" value={form.default_namespace} onChange={(event) => setForm({ ...form, default_namespace: event.target.value })} />
        </div>
        <Textarea label="Kubeconfig" className="min-h-44" value={form.kubeconfig} onChange={(event) => setForm({ ...form, kubeconfig: event.target.value })} placeholder={'apiVersion: v1\nclusters:\n  - cluster: ...'} hint="Embedded token or client certificate and key required. Exec plugins and credential file references are unsupported." />
        {save.error && <ErrorState error={save.error} />}
      </fieldset>
    </form>
  </Dialog>
}

function K3sGuide() {
  const [copied, setCopied] = useState(null)
  const commands = [
    { label: 'Download the installer', value: 'curl -sfL https://get.k3s.io -o /tmp/k3s-install.sh' },
    { label: 'Inspect, then install the server', value: 'less /tmp/k3s-install.sh && sudo sh /tmp/k3s-install.sh' },
    { label: 'Read the kubeconfig', value: "sudo sed 's/127.0.0.1/SERVER_IP/' /etc/rancher/k3s/k3s.yaml" },
  ]
  async function copy(index, value) { await navigator.clipboard.writeText(value); setCopied(index); window.setTimeout(() => setCopied(null), 1600) }
  return <div className="border-t p-3"><p className="text-xs leading-5 text-muted">Run these commands on the Linux server over SSH.</p><ol className="mt-3 grid gap-3">{commands.map((command, index) => <li key={command.label}><p className="mb-1.5 text-xs font-medium text-muted">{index + 1}. {command.label}</p><div className="flex min-w-0 items-center gap-2 rounded-[var(--radius-sm)] border bg-surface-raised p-2"><code className="scroll-cue min-w-0 flex-1 overflow-x-auto whitespace-nowrap px-1 font-mono text-[0.6875rem]">{command.value}</code><Button type="button" variant="ghost" size="sm" aria-label={`Copy ${command.label}`} onClick={() => copy(index, command.value)}>{copied === index ? <Check className="size-3.5" aria-hidden="true" /> : <Copy className="size-3.5" aria-hidden="true" />}</Button></div></li>)}</ol></div>
}
