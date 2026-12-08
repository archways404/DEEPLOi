import { useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Check, FileCode2, Gauge, Network, ShieldCheck } from 'lucide-react'
import { Link } from 'react-router'
import { useAuth } from '../app/providers'
import { Button, Dialog, ErrorState, Input, SelectField, Status, Textarea } from '../components/ui'
import { CheckGateReview } from '../components/checkgate-review'
import { KubernetesVariables } from '../components/kubernetes-variables'
import { queries } from '../lib/api'
import { scalingLabel } from '../lib/kubernetes-application'
import { formatTime, shortSha } from '../lib/utils'

export function ApplicationPlanDialog({ mode: initialMode, clusters, selectedCluster, environmentId, environment, demo, onClose, onConnect, onQueued }) {
  const publicDemo = Boolean(useAuth().bootstrap?.public_demo)
  const client = useQueryClient()
  const availableClusters = clusters.filter((cluster) => cluster.status === 'connected' && (environmentId || (cluster.ownership_class !== 'managed' && !cluster.project_group_id)))
  const [clusterId, setClusterId] = useState(() =>
    availableClusters.find((cluster) => cluster.id === selectedCluster?.id)?.id || (availableClusters.length === 1 ? availableClusters[0].id : ''),
  )
  const target = availableClusters.find((cluster) => cluster.id === (environmentId ? environment?.cluster_id : clusterId))
  const [mode, setMode] = useState(initialMode)
  const [imageForm, setImageForm] = useState(publicDemo
    ? { name: 'demo-web', namespace: 'demo-web', image: 'nginx:1.27-alpine', port: '80' }
    : { name: '', namespace: '', image: '', port: '' })
  const [manifest, setManifest] = useState(() => manifestForPlacement(environment?.project_slug, environment?.kubernetes_namespace))
  const [gitReview, setGitReview] = useState(null)
  const [editingVariables, setEditingVariables] = useState(null)
  const [variablesReview, setVariablesReview] = useState(null)
  const plan = useMutation({
    mutationFn: async (manifest) => ({ manifest, plan: await queries.applicationPlan(manifest, environmentId) }),
  })
  const requiresApprovals = Number(environment?.required_reviewers) > 0
  const apply = useMutation({
    mutationFn: async ({ id, document }) => {
      if (publicDemo) return { simulated: true }
      return gitReview
        ? queries.applyBranchReview(id, environmentId, gitReview.id, currentPlan.manifest_hash)
        : queries.applyApplication(id, document, environmentId, currentPlan.manifest_hash)
    },
    onSuccess: (data, { id }) => {
      if (data.status === 'awaiting_approval') {
        void client.invalidateQueries({ queryKey: ['kubernetes-approvals', data.group_id] })
        return
      }
      if (publicDemo) return
      onQueued(id)
      void client.invalidateQueries({ queryKey: ['cluster-applications', id] })
    },
  })
  const scaling = useMutation({
    mutationFn: (update) => queries.updateApplicationScaling(document, update, environmentId),
    onSuccess: (data) => {
      setManifest(data.manifest)
      setMode('manifest')
      plan.reset()
      apply.reset()
      variables.reset()
      setVariablesReview(null)
    },
  })
  const variables = useMutation({
    mutationFn: (update) => queries.updateApplicationVariables(document, update, environmentId),
    onSuccess: (data) => {
      setManifest(data.manifest)
      setMode('manifest')
      setEditingVariables(null)
      setVariablesReview(data)
      plan.reset()
      scaling.reset()
      apply.reset()
    },
  })
  const guided = mode === 'image'
  const document = guided ? imageManifest(imageForm) : manifest
  const review = gitReview || variablesReview || scaling.data || plan.data
  const currentPlan = review?.manifest === document ? review.plan : null
  const busy = plan.isPending || scaling.isPending || variables.isPending || apply.isPending
  const editorLocked = busy || Boolean(editingVariables)
  const portValid = !imageForm.port || (/^[0-9]+$/.test(imageForm.port) && Number(imageForm.port) >= 1 && Number(imageForm.port) <= 65535)
  const canValidate = guided ? Boolean(imageForm.name.trim() && imageForm.image.trim() && portValid) : Boolean(manifest.trim())
  const canApply = target && currentPlan && (currentPlan.production_ready || demo) && !editorLocked && !apply.isSuccess

  function resetReview() {
    plan.reset()
    scaling.reset()
    apply.reset()
    variables.reset()
    setVariablesReview(null)
  }

  function updateImage(field, value) {
    setImageForm((current) => ({ ...current, [field]: value }))
    resetReview()
  }

  function openManifest() {
    setManifest(document)
    setMode('manifest')
  }

  function reviewCommit(data) {
    setManifest(data.manifest)
    setMode('manifest')
    setEditingVariables(null)
    resetReview()
    setGitReview(data)
  }

  return <Dialog
    open
    onClose={onClose}
    title={publicDemo ? 'Preview a Kubernetes application' : 'Plan and apply an application'}
    description={publicDemo ? 'Render a plan and simulate its rollout to the sample cluster.' : 'Review the resources DEEPLOi will send to Kubernetes before you apply.'}
    size="lg"
    actions={<>
      <Button variant="secondary" onClick={onClose}>Close</Button>
      {!gitReview && <Button variant={currentPlan ? 'secondary' : 'primary'} type="submit" form="kubernetes-app-plan" loading={plan.isPending} disabled={!canValidate || editorLocked}>Validate and render</Button>}
      <Button loading={apply.isPending} disabled={!canApply} onClick={() => apply.mutate({ id: target.id, document })}>{publicDemo ? 'Simulate rollout' : requiresApprovals ? 'Request deployment approval' : 'Apply to cluster'}</Button>
    </>}
  >
    <div className="grid grid-cols-1 gap-5">
      {environment ? <div className="grid gap-3 rounded-[var(--radius-md)] border bg-info-soft p-4 text-info sm:grid-cols-3">
        <div><p className="text-xs">Project / environment</p><p className="mt-1 text-sm font-semibold">{environment.project_name} / {environment.name}</p></div>
        <div><p className="text-xs">Assigned cluster</p><p className="mt-1 text-sm font-semibold">{environment.cluster_name}</p></div>
        <div><p className="text-xs">Namespace boundary</p><p className="mt-1 break-all font-mono text-xs font-semibold">{environment.kubernetes_namespace}</p></div>
      </div> : availableClusters.length > 0 && <SelectField
        label="Target cluster"
        value={target?.id || ''}
        disabled={editorLocked}
        options={availableClusters.map((cluster) => ({ value: cluster.id, label: cluster.name }))}
        onChange={(id) => { setClusterId(id); apply.reset() }}
      />}

      {!target && (environmentId || !availableClusters.length) && <div className="rounded-[var(--radius-md)] border bg-surface-inset p-4 text-sm">
        {environmentId ? <p>{environment ? 'Test the assigned cluster connection before applying.' : 'This project environment is unavailable. Open the planner from its environment page.'}</p>
          : clusters.some((cluster) => cluster.ownership_class === 'managed' && cluster.status === 'connected') ? <p>For a managed cluster, <Link className="font-semibold text-accent underline" to="/projects">open a project environment</Link> assigned to that cluster and its approved namespace.</p>
            : <div className="flex flex-wrap items-center gap-3"><p>{clusters.length ? 'Test a cluster connection from the Kubernetes page before applying.' : 'Connect and test a Kubernetes cluster before applying.'}</p>
              {!clusters.length && <Button size="sm" variant="secondary" onClick={onConnect}>Connect cluster</Button>}</div>}
      </div>}

      {!demo && environment?.runtime_engine === 'kubernetes' && environment.repository_provider === 'github' &&
        <BranchReviews key={environment.id} environment={environment} selected={gitReview?.id} disabled={editorLocked} onReview={reviewCommit} />}
      {gitReview && <div className="flex flex-wrap items-center justify-between gap-2 rounded-[var(--radius-sm)] border bg-info-soft px-3 py-2 text-sm text-info">
        <p className="min-w-0 break-all">Reviewing commit <code title={gitReview.commit_sha}>{shortSha(gitReview.commit_sha)}</code></p>
        <Button type="button" variant="secondary" size="sm" disabled={busy} onClick={() => { setGitReview(null); resetReview() }}>Edit as draft</Button>
      </div>}
      <form id="kubernetes-app-plan" className="grid gap-4" onSubmit={(event) => {
        event.preventDefault()
        if (canValidate && !editorLocked && !gitReview) { resetReview(); plan.mutate(document) }
      }}>
        <fieldset disabled={editorLocked} className="grid min-w-0 gap-4">
        {guided ? <>
          <div className="flex flex-wrap items-start justify-between gap-2 border-b pb-3">
            <div><h3 className="text-sm font-semibold">Deploy a container image</h3><p className="mt-1 text-xs text-muted">Starts with a single instance.</p></div>
            <Button type="button" variant="secondary" size="sm" disabled={busy || !portValid} onClick={openManifest}><FileCode2 className="size-4" aria-hidden="true" />Edit manifest</Button>
          </div>
          <div className="grid gap-4 sm:grid-cols-2">
            <Input label="Application name" value={imageForm.name} onChange={(event) => updateImage('name', event.target.value)} placeholder="home-dashboard" maxLength={63} autoComplete="off" required disabled={busy} />
            <Input label="Namespace" value={imageForm.namespace} onChange={(event) => updateImage('namespace', event.target.value)} placeholder={imageForm.name.trim() || 'Same as application name'} maxLength={63} autoComplete="off" disabled={busy}
              hint="Use an existing namespace dedicated to this app. Leave blank to use the application name." />
          </div>
          <Input label="Container image" value={imageForm.image} onChange={(event) => updateImage('image', event.target.value)} placeholder="registry.example.com/team/app@sha256:…" maxLength={255} autoComplete="off" required disabled={busy}
            hint="Use an image pinned by SHA-256 digest to apply on a real cluster. You can preview with a tag." />
          <Input label="Container port (optional)" type="number" min="1" max="65535" value={imageForm.port} onChange={(event) => updateImage('port', event.target.value)} disabled={busy}
            error={!portValid ? 'Enter a whole number from 1 to 65535.' : undefined}
            hint="Creates an internal Service. Leave blank for a worker that accepts no traffic." />
        </> : <Textarea label="deplj.yaml" className="min-h-72" value={manifest} disabled={busy} readOnly={Boolean(gitReview)} onChange={(event) => {
          setManifest(event.target.value)
          resetReview()
        }} hint={environmentId ? 'The server verifies the application name, cluster, and namespace against this environment.' : 'Use the DEEPLOi Application schema to configure components, storage, environment variables, scaling, and migrations.'} />}
        </fieldset>
      </form>

      {(plan.error || scaling.error || apply.error) && <ErrorState error={plan.error || scaling.error || apply.error} />}
      {currentPlan && <>
        <KubernetesVariables components={currentPlan.components} variables={currentPlan.component_variables} inherited={currentPlan.inherited_variables} editing={editingVariables} readOnly={Boolean(gitReview)} disabled={busy} mutation={variables}
          onEdit={setEditingVariables} onCancel={() => { setEditingVariables(null); variables.reset() }} onReview={variables.mutate} />
        {variablesReview && !apply.isSuccess && <p role="status" className="rounded-[var(--radius-sm)] bg-success-soft p-3 text-sm text-success">Variables updated in the plan. Apply to deploy the changes.</p>}
        <PlanResult plan={currentPlan} />
        <CheckGateReview environmentId={environmentId} connection={environment?.checkgate} />
        {!gitReview && <ScalingEditor plan={currentPlan} mutation={scaling} disabled={editorLocked} />}
      </>}
      {apply.data?.simulated && <div role="status" className="rounded-[var(--radius-md)] border bg-success-soft p-4 text-sm text-success">Simulated rollout complete on {target?.name}.</div>}
      {apply.data?.status === 'awaiting_approval' && <div role="status" className="space-y-2 rounded-[var(--radius-md)] border bg-surface-raised p-4 text-sm">
        <p className="font-semibold">Deployment approval requested</p>
        <Link className="text-accent-strong underline" to={`/projects/groups/${encodeURIComponent(apply.data.group_id)}#kubernetes-approvals`}>Open project approvals</Link>
      </div>}
      {apply.data && apply.data.status !== 'awaiting_approval' && !apply.data.simulated && <div role="status" className="rounded-[var(--radius-md)] border bg-success-soft p-4 text-sm text-success">
        <p className="font-semibold">{apply.data.idempotent ? 'Application already matches this plan' : 'Application queued'}</p>
        <p className="mt-1 text-xs">{apply.data.idempotent ? 'No rollout required' : `Follow rollout status under Managed applications on ${target?.name}.`}</p>
        {apply.data.job_id && <p className="mt-1 font-mono text-xs">job {apply.data.job_id}</p>}
      </div>}
    </div>
  </Dialog>
}

function BranchReviews({ environment, selected, disabled, onReview }) {
  const client = useQueryClient()
  const key = ['branch-reviews', environment.id]
  const reviews = useQuery({
    queryKey: key,
    queryFn: () => queries.branchReviews(environment.id),
    refetchInterval: (query) => query.state.data?.items.some((item) => ['queued', 'running', 'retrying'].includes(item.status)) ? 1500 : 8000,
  })
  const prepare = useMutation({
    mutationFn: () => queries.prepareBranchReview(environment.id),
    onSuccess: () => client.invalidateQueries({ queryKey: key }),
  })
  const review = useMutation({
    mutationFn: (id) => queries.branchReview(environment.id, id),
    onSuccess: onReview,
  })
  const items = reviews.data?.items || []
  return <section className="grid gap-3 rounded-[var(--radius-md)] border bg-surface-inset p-4" aria-labelledby="kubernetes-branch-reviews">
    <div className="flex flex-wrap items-start justify-between gap-3">
      <div className="min-w-0">
        <h3 id="kubernetes-branch-reviews" className="text-sm font-semibold">Branch reviews</h3>
        <p className="mt-1 break-words text-xs text-muted"><code>{environment.branch_pattern}</code> · <code>deplj.yaml</code></p>
      </div>
      {!environment.pull_request_preview && <Button size="sm" variant="secondary" loading={prepare.isPending} disabled={disabled || review.isPending} onClick={() => prepare.mutate()}>Prepare branch</Button>}
    </div>
    {reviews.isPending ? <p role="status" className="text-xs text-muted">Loading branch reviews</p>
      : !items.length && !reviews.error && <p className="text-xs text-muted">Prepare the branch now, or configure a GitHub push webhook.</p>}
    {items.length > 0 && <ul className="max-h-56 divide-y overflow-y-auto">
      {items.map((item) => <li key={item.id} className="grid gap-1 py-2">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex min-w-0 flex-wrap items-center gap-2 text-xs">
            {item.commit_sha && <code title={item.commit_sha}>{shortSha(item.commit_sha)}</code>}
            <span className="text-muted">{formatTime(item.created_at)}</span>
            <Status value={item.status === 'succeeded' ? 'ready' : item.status} />
          </div>
          {item.status === 'succeeded' && <Button size="sm" variant="secondary" disabled={disabled || review.isPending || selected === item.id} onClick={() => review.mutate(item.id)}>{selected === item.id ? 'Review open' : 'Review commit'}</Button>}
        </div>
        {item.error_message && item.status === 'failed' && <p className="text-xs text-danger">{item.error_message}</p>}
      </li>)}
    </ul>}
    {(reviews.error || prepare.error || review.error) && <ErrorState error={reviews.error || prepare.error || review.error} />}
  </section>
}

function imageManifest({ name, namespace, image, port }) {
  const application = name.trim()
  return [
    'apiVersion: deplj.io/v1alpha1',
    'kind: Application',
    'metadata:',
    `  name: ${JSON.stringify(application)}`,
    `  namespace: ${JSON.stringify(namespace.trim() || application)}`,
    'spec:',
    '  services:',
    '    - name: app',
    `      image: ${JSON.stringify(image.trim())}`,
    ...(port ? ['      ports:', '        - name: app', `          containerPort: ${Number(port)}`] : []),
    '',
  ].join('\n')
}

function PlanResult({ plan }) {
  const isolation = plan.isolation
  return <div className="grid grid-cols-1 gap-4">
    <div className="rounded-[var(--radius-md)] border bg-success-soft p-4 text-sm text-success"><div className="flex items-center gap-2 font-semibold"><Check className="size-4" aria-hidden="true" />Valid application plan</div><p className="mt-2 text-xs">{plan.components.length} workloads, {plan.migrations.length} migration jobs, namespace {plan.namespace}</p></div>
    <div className="grid gap-2">{plan.components.map((component) => <div key={component.name} className="grid gap-3 rounded-[var(--radius-sm)] bg-surface-inset px-3 py-3 sm:grid-cols-[minmax(0,1fr)_auto] sm:items-center"><div><div className="flex flex-wrap items-center gap-2"><p className="font-mono text-xs font-semibold">{component.name}</p><span className="rounded-full bg-surface-raised px-2 py-1 text-[0.625rem] font-semibold text-muted">{scalingLabel(component)}</span></div><p className="mt-1 text-[0.6875rem] text-muted">{component.update_behavior}</p>{component.scaling?.mode === 'automatic' && <p className="mt-2 flex flex-wrap items-center gap-2 text-[0.6875rem] text-info"><Gauge className="size-3.5" aria-hidden="true" />{metricLabel(component.scaling)}<span className="text-muted">Metrics Server required</span></p>}</div><span className="font-mono text-[0.6875rem] text-muted">{component.workload} · {component.scaling?.mode === 'automatic' ? `${component.scaling.min_replicas} to ${component.scaling.max_replicas}` : component.replicas}</span></div>)}</div>
    {plan.components.some((component) => component.scheduling) && <div className="rounded-[var(--radius-md)] border bg-info-soft p-4 text-xs text-info"><p className="font-semibold">Replica scheduling</p><ul className="mt-2 grid gap-1.5">{plan.components.map((component) => <li key={component.name}><span className="font-mono font-semibold">{component.name}</span> · {component.scheduling}</li>)}</ul></div>}
    {isolation && <section aria-labelledby="isolation-plan-title" className="rounded-[var(--radius-md)] border bg-surface-inset p-4"><div className="flex items-start gap-3"><ShieldCheck className="mt-0.5 size-5 shrink-0 text-accent" aria-hidden="true" /><div><h2 id="isolation-plan-title" className="font-semibold">Namespace safety plan</h2><p className="mt-1 text-xs leading-5 text-muted">Review the identity, capacity, traffic, and secret boundaries applied with this application.</p></div></div><div className="mt-4 grid gap-3 md:grid-cols-2">
      <IsolationCard icon={ShieldCheck} title="Workload identity"><p className="font-mono text-xs font-semibold text-foreground">{isolation.service_account}</p><p className="mt-1">{isolation.rbac}</p><p className="mt-1">API token mount {isolation.automount_service_account_token ? 'enabled' : 'disabled'}</p></IsolationCard>
      <IsolationCard icon={Gauge} title="Capacity guardrail"><p>{Object.entries(isolation.resource_quota).map(([name, value]) => `${name} ${value}`).join(' · ')}</p><p className="mt-2">Defaults {isolation.container_defaults.cpu_request} CPU / {isolation.container_defaults.memory_request} memory; limits {isolation.container_defaults.cpu_limit} CPU / {isolation.container_defaults.memory_limit} memory.</p></IsolationCard>
      <IsolationCard icon={Network} title="Traffic boundary"><p>{isolation.network_policy.ingress}</p><p className="mt-1">{isolation.network_policy.egress}</p>{isolation.network_policy.public_components.length > 0 && <p className="mt-2 font-mono text-foreground">Public: {isolation.network_policy.public_components.join(', ')}</p>}</IsolationCard>
      <IsolationCard icon={FileCode2} title="Secret prerequisites">{isolation.secret_dependencies.length > 0 ? <ul className="grid gap-1">{isolation.secret_dependencies.map((secret) => <li key={secret.name}><span className="font-mono text-foreground">{secret.name}</span> · {secret.keys.join(', ')}</li>)}</ul> : <p>No Kubernetes Secret references declared.</p>}<p className="mt-2">Values are never rendered into the generated YAML.</p></IsolationCard>
    </div></section>}
    {plan.warnings.length > 0 && <div className="rounded-[var(--radius-md)] border bg-warning-soft p-4 text-xs text-warning">{plan.warnings.map((warning) => <p key={warning}>{warning}</p>)}</div>}
    <details className="rounded-[var(--radius-md)] border bg-surface-inset"><summary className="cursor-pointer px-4 py-3 text-sm font-semibold">Generated Kubernetes YAML</summary><pre className="scroll-cue max-h-72 overflow-auto border-t p-4 font-mono text-[0.6875rem] leading-5 text-muted">{plan.manifest_yaml}</pre></details>
  </div>
}

function IsolationCard({ icon: Icon, title, children }) {
  return <article className="rounded-[var(--radius-sm)] border bg-surface p-3"><div className="flex items-center gap-2"><Icon className="size-4 text-accent" aria-hidden="true" /><h3 className="text-xs font-semibold">{title}</h3></div><div className="mt-2 text-[0.6875rem] leading-5 text-muted">{children}</div></article>
}

function ScalingEditor({ plan, mutation, disabled }) {
  const components = plan.components.filter((component) => component.role === 'stateless')
  if (!components.length) return null
  return <section aria-labelledby="scaling-editor-title" className="rounded-[var(--radius-md)] border bg-surface-inset p-4"><div className="flex items-start gap-3"><Gauge className="mt-0.5 size-5 shrink-0 text-accent" aria-hidden="true" /><div><h2 id="scaling-editor-title" className="font-semibold">Component scaling</h2><p className="mt-1 text-xs leading-5 text-muted">Choose how each stateless component runs. DEEPLOi rewrites and revalidates the manifest; stateful services remain single-instance.</p></div></div><div className="mt-4 grid gap-3">{components.map((component) => <ScalingRow key={`${component.name}-${component.scaling.mode}-${component.scaling.min_replicas}-${component.scaling.max_replicas}`} component={component} mutation={mutation} disabled={disabled} />)}</div></section>
}

function ScalingRow({ component, mutation, disabled }) {
  const [form, setForm] = useState(() => ({
    mode: component.scaling.mode,
    replicas: String(component.scaling.desired_replicas || 1),
    minReplicas: String(component.scaling.min_replicas || 1),
    maxReplicas: String(component.scaling.max_replicas || 3),
    cpuUtilization: component.scaling.cpu_utilization == null ? '' : String(component.scaling.cpu_utilization),
    memoryUtilization: component.scaling.memory_utilization == null ? '' : String(component.scaling.memory_utilization),
    cpuRequest: component.resources?.requests?.cpu || '',
    memoryRequest: component.resources?.requests?.memory || '',
    cpuLimit: component.resources?.limits?.cpu || '',
    memoryLimit: component.resources?.limits?.memory || '',
  }))
  const automatic = form.mode === 'automatic'
  const fixed = form.mode === 'fixed'
  const updating = mutation.isPending && mutation.variables?.service === component.name
  function submit() {
    const optionalNumber = (value) => value === '' ? null : Number(value)
    const hasResources = [form.cpuRequest, form.memoryRequest, form.cpuLimit, form.memoryLimit].some(Boolean)
    mutation.mutate({
      service: component.name,
      scaling: {
        mode: form.mode,
        replicas: fixed ? Number(form.replicas) : null,
        minReplicas: automatic ? Number(form.minReplicas) : null,
        maxReplicas: automatic ? Number(form.maxReplicas) : null,
        cpuUtilization: automatic ? optionalNumber(form.cpuUtilization) : null,
        memoryUtilization: automatic ? optionalNumber(form.memoryUtilization) : null,
      },
      resources: hasResources ? { requests: { cpu: form.cpuRequest || null, memory: form.memoryRequest || null }, limits: { cpu: form.cpuLimit || null, memory: form.memoryLimit || null } } : null,
    })
  }
  return <article className="rounded-[var(--radius-sm)] border bg-surface p-4"><div className="grid gap-4 lg:grid-cols-[minmax(10rem,0.7fr)_minmax(0,1.3fr)]"><div><p className="font-mono text-sm font-semibold">{component.name}</p><p className="mt-1 text-xs text-muted">{component.workload} · configure independently</p></div><SelectField label={`${component.name} scaling mode`} value={form.mode} onChange={(mode) => setForm({ ...form, mode })} options={[{ value: 'single', label: 'Single instance', detail: 'One predictable copy' }, { value: 'fixed', label: 'Fixed replicas', detail: 'Keep an exact number running' }, { value: 'automatic', label: 'Automatic scaling', detail: 'Respond to CPU or memory use' }]} /></div>{fixed && <div className="mt-4 grid gap-3 sm:grid-cols-2"><Input label="Replicas" type="number" min="1" max="50" value={form.replicas} onChange={(event) => setForm({ ...form, replicas: event.target.value })} /></div>}{automatic && <div className="mt-4 grid gap-3 sm:grid-cols-2 lg:grid-cols-4"><Input label="Minimum replicas" type="number" min="1" max="50" value={form.minReplicas} onChange={(event) => setForm({ ...form, minReplicas: event.target.value })} /><Input label="Maximum replicas" type="number" min="1" max="50" value={form.maxReplicas} onChange={(event) => setForm({ ...form, maxReplicas: event.target.value })} /><Input label="CPU target (%)" type="number" min="1" max="100" value={form.cpuUtilization} onChange={(event) => setForm({ ...form, cpuUtilization: event.target.value })} /><Input label="Memory target (%)" type="number" min="1" max="100" value={form.memoryUtilization} onChange={(event) => setForm({ ...form, memoryUtilization: event.target.value })} /><Input label="CPU request" value={form.cpuRequest} placeholder="200m" onChange={(event) => setForm({ ...form, cpuRequest: event.target.value })} /><Input label="Memory request" value={form.memoryRequest} placeholder="256Mi" onChange={(event) => setForm({ ...form, memoryRequest: event.target.value })} /><Input label="CPU limit" value={form.cpuLimit} placeholder="1" onChange={(event) => setForm({ ...form, cpuLimit: event.target.value })} /><Input label="Memory limit" value={form.memoryLimit} placeholder="512Mi" onChange={(event) => setForm({ ...form, memoryLimit: event.target.value })} /></div>}<div className="mt-4 flex flex-wrap items-center justify-between gap-3"><p className="text-[0.6875rem] leading-5 text-muted">{automatic ? 'Automatic scaling requires Metrics Server and a request for every selected metric.' : fixed ? 'Only this component changes replica count.' : 'Single instance is the simplest default.'}</p><Button variant="secondary" size="sm" loading={updating} disabled={disabled} onClick={submit}>Update {component.name}</Button></div></article>
}

function metricLabel(scaling) {
  return [scaling.cpu_utilization && `CPU ${scaling.cpu_utilization}%`, scaling.memory_utilization && `Memory ${scaling.memory_utilization}%`].filter(Boolean).join(' · ')
}

function manifestForPlacement(application, namespace) {
  if (!application || !namespace) return EXAMPLE_MANIFEST
  return EXAMPLE_MANIFEST
    .replace('name: studio', `name: ${application}`)
    .replace('namespace: studio-prod', `namespace: ${namespace}`)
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
      scaling:
        mode: automatic
        minReplicas: 2
        maxReplicas: 8
        cpuUtilization: 70
        memoryUtilization: 75
      resources:
        requests:
          cpu: 200m
          memory: 256Mi
        limits:
          cpu: 1
          memory: 512Mi
      dependencies: [api]
      ports:
        - name: http
          containerPort: 3000
          public: true
    - name: api
      image: ghcr.io/acme/studio-api:0.0.2
      scaling:
        mode: fixed
        replicas: 3
      dependencies: [database]
      ports:
        - name: http
          containerPort: 8080
    - name: database
      image: postgres:18-alpine
      role: database
      storage:
        size: 20Gi
        mountPath: /var/lib/postgresql/data
  migrations:
    - name: schema
      image: ghcr.io/acme/studio-api:0.0.2
      command: ["/app/migrate", "up"]
`
