import { useMemo, useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Check, CloudCog, Copy, Database, ExternalLink, FileCode2, Layers3, Network, Plus, Server, ShieldCheck, TerminalSquare } from 'lucide-react'
import { api, queries } from '../lib/api'
import { Button, Card, Dialog, EmptyState, ErrorState, Input, LoadingState, Status, Textarea } from '../components/ui'
import { formatTime } from '../lib/utils'

export function ClustersPage() {
  const query = useQuery({ queryKey: ['clusters'], queryFn: queries.clusters })
  const client = useQueryClient()
  const [open, setOpen] = useState(false)
  const [blueprintOpen, setBlueprintOpen] = useState(false)
  const [manifest, setManifest] = useState(EXAMPLE_MANIFEST)
  const [method, setMethod] = useState('k3s')
  const [form, setForm] = useState({ name: 'Home cluster', provider: 'k3s', server_url: '', context_name: '', default_namespace: 'deplj-system', kubeconfig: '' })
  const save = useMutation({ mutationFn: () => api('/clusters', { method: 'POST', body: form }), onSuccess: async () => { await client.invalidateQueries({ queryKey: ['clusters'] }); setOpen(false) } })
  const test = useMutation({ mutationFn: (id) => api(`/clusters/${id}/test`, { method: 'POST' }), onSuccess: () => client.invalidateQueries({ queryKey: ['clusters'] }) })
  const plan = useMutation({ mutationFn: () => queries.applicationPlan(manifest) })
  if (query.isLoading) return <LoadingState label="Loading clusters" />
  if (query.error) return <ErrorState error={query.error} retry={query.refetch} />
  const clusters = query.data.items
  return <div className="space-y-8 signal-in">
    <header className="grid gap-6 xl:grid-cols-[minmax(0,1fr)_auto] xl:items-end"><div><div className="mb-4 flex items-center gap-3"><span className="font-mono text-[0.6875rem] font-semibold uppercase tracking-[0.16em] text-accent">Infrastructure</span><span className="h-px w-12 bg-border-strong" /></div><h1 className="max-w-[18ch] text-balance text-5xl font-semibold tracking-[-0.055em] sm:text-6xl">Kubernetes without the ceremony.</h1><p className="mt-5 max-w-[65ch] text-sm leading-6 text-muted">Install a small k3s control plane, connect any conformant Kubernetes cluster, then model each application component with an inspectable DEPLj manifest.</p></div><div className="flex flex-wrap gap-2"><Button variant="secondary" onClick={() => setBlueprintOpen(true)}><FileCode2 className="size-4" />Plan application</Button><Button onClick={() => setOpen(true)}><Plus className="size-4" />Connect cluster</Button></div></header>

    <section className="grid gap-4 lg:grid-cols-3"><Capability icon={ShieldCheck} title="Encrypted credentials" detail="Kubeconfigs use the same XChaCha20 vault as runtime secrets." /><Capability icon={Network} title="Capability probe" detail="DEPLj asks the API for its server version before reporting connected." /><Capability icon={TerminalSquare} title="Reviewed bootstrap" detail="The UI shows each k3s command. Nothing runs on a host without you." /></section>

    <section><div className="mb-4 flex items-end justify-between gap-4"><div><p className="font-mono text-[0.6875rem] font-semibold uppercase tracking-[0.12em] text-muted">Cluster inventory</p><h2 className="mt-2 text-2xl font-semibold tracking-tight">Control planes</h2></div><span className="font-mono text-xs text-muted">{clusters.length} configured</span></div>{clusters.length ? <div className="grid gap-4 xl:grid-cols-2">{clusters.map((cluster) => <ClusterCard key={cluster.id} cluster={cluster} onTest={() => test.mutate(cluster.id)} testing={test.isPending && test.variables === cluster.id} result={test.variables === cluster.id ? test.data : null} error={test.variables === cluster.id ? test.error : null} />)}</div> : <EmptyState icon={CloudCog} title="No clusters connected" description="Start with k3s on one Linux host, or add a kubeconfig for an existing cluster." action={<Button onClick={() => setOpen(true)}>Connect the first cluster</Button>} />}</section>

    <section><div className="mb-4"><p className="font-mono text-[0.6875rem] font-semibold uppercase tracking-[0.12em] text-muted">Application model</p><h2 className="mt-2 text-2xl font-semibold tracking-tight">Independent component lifecycles</h2></div><div className="grid gap-4 lg:grid-cols-[1.15fr_0.85fr]"><Card tone="raised"><div className="flex items-start gap-4"><span className="grid size-11 shrink-0 place-items-center rounded-[var(--radius-md)] bg-accent-soft text-accent"><Layers3 className="size-5" /></span><div><h3 className="text-lg font-semibold">One application, several workloads</h3><p className="mt-2 max-w-[65ch] text-sm leading-6 text-muted">The manifest separates web, API, workers, databases, and migration jobs. Applying a new web image updates only the web Deployment. API replicas scale independently.</p></div></div><div className="mt-6 grid gap-3 sm:grid-cols-3"><Lifecycle label="Web" value="Deployment" detail="Rolling update" /><Lifecycle label="API" value="Deployment" detail="Independent replicas" /><Lifecycle label="Database" value="StatefulSet" detail="One replica + stable PVC" /></div><Button className="mt-6" onClick={() => setBlueprintOpen(true)}>Validate a manifest</Button></Card><Card tone="inset"><Database className="size-5 text-accent" /><h3 className="mt-4 font-semibold">Database safety defaults</h3><ul className="mt-3 grid gap-3 text-xs leading-5 text-muted"><li>Database and stateful roles require persistent storage.</li><li>Stateful services are limited to one replica in this release.</li><li>Stable workload names preserve PVC identity between releases.</li><li>OnDelete updates require an explicit database pod replacement.</li></ul></Card></div></section>

    <Card tone="inset" className="grid gap-6 lg:grid-cols-[minmax(0,1fr)_auto] lg:items-center"><div><p className="font-mono text-[0.6875rem] font-semibold uppercase tracking-[0.12em] text-muted">Technical preview boundary</p><h2 className="mt-3 text-xl font-semibold">Cluster onboarding and health are live in v0.0.2.</h2><p className="mt-2 max-w-[70ch] text-sm leading-6 text-muted">Docker remains the default deployment engine. Kubernetes workload promotion is intentionally capability-gated until registry and namespace policies are verified for the target cluster.</p></div><a href="https://docs.k3s.io/" target="_blank" rel="noreferrer" className="inline-flex min-h-[var(--control-md)] items-center justify-center gap-2 rounded-[var(--radius-sm)] border border-border-strong bg-surface-raised px-4 text-sm font-semibold hover:bg-surface-muted">k3s documentation <ExternalLink className="size-4" /></a></Card>

    <Dialog open={open} onClose={() => setOpen(false)} title="Connect a Kubernetes control plane" description="Choose the path that matches your infrastructure. Credentials remain encrypted and are never returned by the API." actions={<><Button variant="secondary" onClick={() => setOpen(false)}>Cancel</Button><Button loading={save.isPending} disabled={!form.name || !form.kubeconfig} onClick={() => save.mutate()}>Save and test later</Button></>}>
      <div className="grid gap-5"><div role="radiogroup" aria-label="Cluster connection method" className="grid grid-cols-2 gap-2">{[['k3s','New k3s'],['kubernetes','Existing cluster']].map(([value,label]) => <button key={value} type="button" role="radio" aria-checked={method === value} onClick={() => { setMethod(value); setForm((current) => ({ ...current, provider: value })) }} className={`flex min-h-11 items-center justify-between rounded-[var(--radius-sm)] border px-3 text-sm font-semibold transition-colors ${method === value ? 'border-accent bg-accent-soft text-accent-strong' : 'bg-surface hover:bg-surface-muted'}`}>{label}{method === value && <Check className="size-4" />}</button>)}</div>
        {method === 'k3s' && <K3sGuide serverUrl={form.server_url} />}
        <div className="grid gap-4 sm:grid-cols-2"><Input label="Cluster name" value={form.name} onChange={(event) => setForm({ ...form, name: event.target.value })} /><Input label="API server" type="url" placeholder="https://192.168.1.30:6443" value={form.server_url} onChange={(event) => setForm({ ...form, server_url: event.target.value })} /><Input label="Kubeconfig context" placeholder="Current context" value={form.context_name} onChange={(event) => setForm({ ...form, context_name: event.target.value })} /><Input label="Default namespace" value={form.default_namespace} onChange={(event) => setForm({ ...form, default_namespace: event.target.value })} /></div>
        <Textarea label="Kubeconfig" className="min-h-44" value={form.kubeconfig} onChange={(event) => setForm({ ...form, kubeconfig: event.target.value })} placeholder={'apiVersion: v1\nclusters:\n  - cluster: ...'} hint="For k3s, copy /etc/rancher/k3s/k3s.yaml and replace 127.0.0.1 with the server address." />
        {save.error && <ErrorState error={save.error} />}
      </div>
    </Dialog>
    <Dialog open={blueprintOpen} onClose={() => setBlueprintOpen(false)} title="Plan a multi-component application" description="DEPLj accepts a constrained application schema, validates lifecycle and storage rules, then renders the Kubernetes resources for inspection." actions={<><Button variant="secondary" onClick={() => setBlueprintOpen(false)}>Close</Button><Button loading={plan.isPending} onClick={() => plan.mutate()}>Validate and render</Button></>}>
      <div className="grid gap-5"><Textarea label="deplj.yaml" className="min-h-72" value={manifest} onChange={(event) => setManifest(event.target.value)} hint="Unknown and privileged fields are rejected. Use digest-pinned images before production apply." />{plan.error && <ErrorState error={plan.error} />}{plan.data && <PlanResult plan={plan.data} />}</div>
    </Dialog>
  </div>
}

function Capability({ icon: Icon, title, detail }) { return <Card className="flex gap-4"><span className="grid size-10 shrink-0 place-items-center rounded-[var(--radius-md)] bg-accent-soft text-accent"><Icon className="size-5" /></span><div><h2 className="text-sm font-semibold">{title}</h2><p className="mt-1 text-xs leading-5 text-muted">{detail}</p></div></Card> }

function ClusterCard({ cluster, onTest, testing, result, error }) {
  return <Card tone="raised" className="p-0 overflow-hidden"><div className="flex items-start justify-between gap-4 border-b p-5"><div className="flex min-w-0 items-start gap-4"><span className="grid size-11 shrink-0 place-items-center rounded-[var(--radius-md)] bg-surface-muted text-muted"><Server className="size-5" /></span><div className="min-w-0"><h3 className="truncate text-lg font-semibold">{cluster.name}</h3><p className="mt-1 font-mono text-xs text-muted">{cluster.provider === 'k3s' ? 'k3s' : 'Kubernetes'} · {cluster.server_url || 'API endpoint hidden'}</p></div></div><Status value={cluster.status} /></div><div className="grid grid-cols-3 divide-x border-b bg-surface-inset"><Datum label="Version" value={cluster.kubernetes_version || 'Unknown'} /><Datum label="Nodes" value={cluster.node_count ?? 'Unknown'} /><Datum label="Namespace" value={cluster.default_namespace} /></div><div className="flex flex-wrap items-center justify-between gap-3 p-5"><p className="text-xs text-muted">{cluster.last_checked_at ? `Checked ${formatTime(cluster.last_checked_at)}` : 'Connection has not been tested'}</p><Button variant="secondary" size="sm" loading={testing} onClick={onTest}>Test connection</Button></div>{(result || error || cluster.last_error) && <div className={`border-t px-5 py-3 text-xs ${error || cluster.last_error ? 'bg-danger-soft text-danger' : 'bg-success-soft text-success'}`}>{error?.message || result?.detail || cluster.last_error}</div>}</Card>
}

function Datum({ label, value }) { return <div className="min-w-0 p-4"><p className="font-mono text-[0.625rem] uppercase tracking-[0.1em] text-subtle">{label}</p><p className="mt-2 truncate font-mono text-xs font-semibold">{value}</p></div> }

function Lifecycle({ label, value, detail }) { return <div className="rounded-[var(--radius-md)] border bg-surface-inset p-4"><p className="font-mono text-[0.625rem] uppercase tracking-[0.1em] text-muted">{label}</p><p className="mt-3 text-sm font-semibold">{value}</p><p className="mt-1 text-xs text-muted">{detail}</p></div> }

function PlanResult({ plan }) { return <div className="grid gap-4"><div className="rounded-[var(--radius-md)] border bg-success-soft p-4 text-sm text-success"><div className="flex items-center gap-2 font-semibold"><Check className="size-4" />Valid application plan</div><p className="mt-2 text-xs">{plan.components.length} workloads, {plan.migrations.length} migration jobs, namespace {plan.namespace}</p></div><div className="grid gap-2">{plan.components.map((component) => <div key={component.name} className="flex items-center justify-between gap-4 rounded-[var(--radius-sm)] bg-surface-inset px-3 py-2"><div><p className="font-mono text-xs font-semibold">{component.name}</p><p className="mt-1 text-[0.6875rem] text-muted">{component.update_behavior}</p></div><span className="font-mono text-[0.6875rem] text-muted">{component.workload} · {component.replicas}</span></div>)}</div>{plan.warnings.length > 0 && <div className="rounded-[var(--radius-md)] border bg-warning-soft p-4 text-xs text-warning">{plan.warnings.map((warning) => <p key={warning}>{warning}</p>)}</div>}<details className="rounded-[var(--radius-md)] border bg-surface-inset"><summary className="cursor-pointer px-4 py-3 text-sm font-semibold">Generated Kubernetes YAML</summary><pre className="scroll-cue max-h-72 overflow-auto border-t p-4 font-mono text-[0.6875rem] leading-5 text-muted">{plan.manifest_yaml}</pre></details></div> }

function K3sGuide({ serverUrl }) {
  const [copied, setCopied] = useState(null)
  const address = useMemo(() => { try { return new URL(serverUrl).hostname || 'SERVER_IP' } catch { return 'SERVER_IP' } }, [serverUrl])
  const commands = [
    { label: 'Download the installer', value: 'curl -sfL https://get.k3s.io -o /tmp/k3s-install.sh' },
    { label: 'Inspect, then install the server', value: 'less /tmp/k3s-install.sh && sudo sh /tmp/k3s-install.sh' },
    { label: 'Read the kubeconfig', value: `sudo sed 's/127.0.0.1/${address}/' /etc/rancher/k3s/k3s.yaml` },
  ]
  async function copy(index, value) { await navigator.clipboard.writeText(value); setCopied(index); window.setTimeout(() => setCopied(null), 1600) }
  return <div className="rounded-[var(--radius-md)] border bg-surface-inset p-4"><div className="flex items-start gap-3"><TerminalSquare className="mt-0.5 size-5 shrink-0 text-accent" /><div><p className="text-sm font-semibold">Three reviewed host steps</p><p className="mt-1 text-xs leading-5 text-muted">Run these on the Linux server over SSH. DEPLj does not execute them remotely.</p></div></div><ol className="mt-4 grid gap-3">{commands.map((command, index) => <li key={command.label}><p className="mb-1.5 text-xs font-medium text-muted">{index + 1}. {command.label}</p><div className="flex min-w-0 items-center gap-2 rounded-[var(--radius-sm)] border bg-surface-raised p-2"><code className="min-w-0 flex-1 overflow-x-auto whitespace-nowrap px-1 font-mono text-[0.6875rem] scroll-cue">{command.value}</code><Button variant="ghost" size="sm" aria-label={`Copy ${command.label}`} onClick={() => copy(index, command.value)}>{copied === index ? <Check className="size-3.5" /> : <Copy className="size-3.5" />}</Button></div></li>)}</ol></div>
}

const EXAMPLE_MANIFEST = `apiVersion: deplj.io/v1alpha1
kind: Application
metadata:
  name: studio
  namespace: studio-prod
spec:
  services:
    - name: web
      image: ghcr.io/acme/studio-web:0.0.2
      replicas: 2
      dependencies: [api]
      ports:
        - name: http
          containerPort: 3000
          public: true
    - name: api
      image: ghcr.io/acme/studio-api:0.0.2
      replicas: 3
      dependencies: [database]
      ports:
        - name: http
          containerPort: 8080
    - name: database
      image: postgres:18-alpine
      role: database
      replicas: 1
      storage:
        size: 20Gi
        mountPath: /var/lib/postgresql/data
  migrations:
    - name: schema
      image: ghcr.io/acme/studio-api:0.0.2
      command: ["/app/migrate", "up"]
`
