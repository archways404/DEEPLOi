import { ReleaseComparison } from '../components/release-comparison'
import { CheckGateReview } from '../components/checkgate-review'
import { CheckGateLink } from '../components/environment-checkgate'
import { useCallback, useEffect, useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { ArrowLeft, ArrowRight, FolderGit2, Plus } from 'lucide-react'
import { Link, useLocation, useNavigate, useParams } from 'react-router'
import { useAuth } from '../app/providers'
import { Button, Card, Dialog, EmptyState, ErrorState, Input, LoadingState, SelectField, Status, Textarea } from '../components/ui'
import { api, queries } from '../lib/api'
import { KubernetesApprovals } from '../components/kubernetes-approvals'
import { ApprovalHistory } from '../components/approval-history'
import { RejectDeploymentDialog } from '../components/reject-deployment-dialog'
import { ProjectAccess } from '../components/project-access'
import { ProjectK3s } from '../components/project-k3s'
import { ScopedVariables } from '../components/scoped-variables'
import { formatTime, shortSha } from '../lib/utils'

const linkClass = 'inline-flex min-h-9 items-center gap-2 rounded-[var(--radius-sm)] border bg-surface-raised px-3 text-xs font-semibold hover:bg-surface-muted'

export function ProjectGroupCard({ project }) {
  return <Link to={`/projects/groups/${project.id}`} className="group flex min-w-0 items-start justify-between gap-4 rounded-[var(--radius-md)] border bg-surface p-4 hover:border-border-strong hover:bg-surface-raised">
    <div className="min-w-0">
      <p className="break-words font-semibold group-hover:text-accent-strong">{project.name}</p>
      <p className="mt-1 text-xs text-muted">{project.source_count} {project.source_count === 1 ? 'source' : 'sources'} · {project.environment_count} {project.environment_count === 1 ? 'environment' : 'environments'}</p>
    </div>
    <ArrowRight className="mt-1 size-4 shrink-0 text-muted" aria-hidden="true" />
  </Link>
}

export function AssignedProjectsPage() {
  const projects = useQuery({ queryKey: ['project-groups'], queryFn: queries.projectGroups, refetchInterval: 20_000 })
  return <div className="space-y-5">
    <h1 className="text-balance text-3xl font-semibold">Projects</h1>
    {projects.isLoading ? <LoadingState label="Loading projects" /> :
      projects.error ? <ErrorState error={projects.error} retry={projects.refetch} /> :
      projects.data.items.length ? <div className="grid gap-3 sm:grid-cols-2">
        {projects.data.items.map((project) => <ProjectGroupCard key={project.id} project={project} />)}
      </div> :
      <EmptyState icon={FolderGit2} title="No assigned projects" description="Ask the installation owner to grant you access to a project." />}
  </div>
}

export function ProjectGroupForm({ project, onClose, onSaved }) {
  const [name, setName] = useState(project?.name || '')
  const [description, setDescription] = useState(project?.description || '')
  const client = useQueryClient()
  const save = useMutation({
    mutationFn: () => api(project ? `/project-groups/${project.id}` : '/project-groups', {
      method: project ? 'PUT' : 'POST',
      body: { name: name.trim(), description: description.trim() },
    }),
    onSuccess: ({ id }) => {
      void client.invalidateQueries({ queryKey: ['project-groups'] })
      void client.invalidateQueries({ queryKey: ['projects'] })
      void client.invalidateQueries({ queryKey: ['project'] })
      void client.invalidateQueries({ queryKey: ['dashboard'] })
      onSaved(id)
    },
  })
  function dismiss() {
    if (!save.isPending) onClose()
  }

  return <Dialog open onClose={dismiss} size="sm" title={project ? 'Project settings' : 'Create project'}
    description={project ? undefined : 'Group related repositories and environments.'} actions={<>
    <Button variant="ghost" onClick={dismiss} disabled={save.isPending}>Cancel</Button>
    <Button type="submit" form="project-group-form" loading={save.isPending} disabled={!name.trim()}>{project ? 'Save project' : 'Create project'}</Button>
  </>}>
    <form id="project-group-form" className="grid gap-4" onSubmit={(event) => {
      event.preventDefault()
      if (name.trim() && !save.isPending) save.mutate()
    }}>
      <Input label="Project name" value={name} onChange={(event) => setName(event.target.value)} maxLength={80} required />
      <Textarea label="Description (optional)" value={description} onChange={(event) => setDescription(event.target.value)} maxLength={512} rows={2} className="min-h-20 bg-surface font-sans" />
      {save.error && <ErrorState error={save.error} />}
    </form>
  </Dialog>
}

const approvalOptions = [
  { value: '0', label: 'No extra approvals' },
  { value: '1', label: '1 approval' },
  { value: '2', label: '2 distinct approvals' },
  { value: '3', label: '3 distinct approvals' },
]

function ApprovalRuleDialog({ groupId, environment, onClose, refresh }) {
  const [required, setRequired] = useState(String(environment.required_reviewers ?? 0))
  const [expiry, setExpiry] = useState(String(environment.approval_expiry_hours ?? 0))
  const [escalation, setEscalation] = useState(String(environment.approval_escalation_hours ?? 0))
  const invalidWindow = Number(required) > 0 && (
    ![expiry, escalation].every((value) => Number.isInteger(Number(value)) && Number(value) >= 0 && Number(value) <= 65535)
    || (Number(expiry) > 0 && Number(escalation) >= Number(expiry))
  )
  const save = useMutation({
    mutationFn: () => api(`/project-groups/${encodeURIComponent(groupId)}/environments/${encodeURIComponent(environment.id)}/approval-rule`, {
      method: 'PUT',
      body: {
        required_reviewers: Number(required),
        ...(required !== '0' && Number(expiry) !== Number(environment.approval_expiry_hours ?? 0) && { approval_expiry_hours: Number(expiry) }),
        ...(required !== '0' && Number(escalation) !== Number(environment.approval_escalation_hours ?? 0) && { approval_escalation_hours: Number(escalation) }),
      },
    }),
    onSuccess: async () => {
      await refresh()
      onClose()
    },
  })
  return <Dialog open title="Deployment approval rule" description={`${environment.project_name} / ${environment.name}`}
    onClose={() => { if (!save.isPending) onClose() }}
    actions={<>
      <Button variant="secondary" disabled={save.isPending} onClick={onClose}>Cancel</Button>
      <Button loading={save.isPending} disabled={invalidWindow} onClick={() => save.mutate()}>Save rule</Button>
    </>}>
    <div className="space-y-3">
      <SelectField label="Required reviewers" value={required} onChange={setRequired} options={approvalOptions} disabled={save.isPending} />
      {required !== '0' && <>
        <div className="grid gap-3 sm:grid-cols-2">
          <Input label="Escalate after (hours)" type="number" min={0} max={65535} step={1} value={escalation} onChange={(event) => setEscalation(event.target.value)} />
          <Input label="Expire after (hours)" type="number" min={0} max={65535} step={1} value={expiry} onChange={(event) => setExpiry(event.target.value)} />
        </div>
        <p className="text-sm text-muted">Use 0 to turn off either deadline. An escalation must come before expiry when both are set.</p>
      </>}
      <p className="text-pretty text-sm text-muted">Eligible reviewers are project admins and the installation owner. Changing this rule clears the current approval count for pending releases.</p>
      {save.error && <ErrorState error={save.error} />}
    </div>
  </Dialog>
}

export function ProjectGroupPage() {
  const location = useLocation()
  const navigate = useNavigate()
  const { hash } = location
  const { groupId } = useParams()
  const auth = useAuth()
  const demo = Boolean(auth.bootstrap?.demo_mode)
  const publicDemo = Boolean(auth.bootstrap?.public_demo)
  const member = auth.user?.role === 'member'
  const canManage = !demo && !member
  const client = useQueryClient()
  const query = useQuery({ queryKey: ['project-groups', groupId], queryFn: () => queries.projectGroup(groupId), refetchInterval: 20_000 })
  const sources = useQuery({ queryKey: ['projects'], queryFn: queries.projects, enabled: canManage })
  const [historyOpen, setHistoryOpen] = useState(false)
  const historyLinked = hash === '#approval-history-panel'
  const showHistory = historyOpen || historyLinked
  function toggleHistory() {
    setHistoryOpen(!showHistory)
    if (historyLinked) navigate({ pathname: location.pathname, search: location.search, hash: '' }, { replace: true })
  }
  const [rejection, setRejection] = useState(null)
  const [showAccess, setShowAccess] = useState(false)
  const [approval, setApproval] = useState(null)
  const [flagObservation, setFlagObservation] = useState(null)
  const [ruleEnvironment, setRuleEnvironment] = useState(null)
  const [promotion, setPromotion] = useState(null)
  const [queued, setQueued] = useState(null)
  const [editing, setEditing] = useState(false)
  const [showVariables, setShowVariables] = useState(false)
  const closeSettings = useCallback(() => setEditing(false), [])
  const [selectedSource, setSelectedSource] = useState('')
  const move = useMutation({
    mutationFn: ({ id, destination }) => api(`/projects/${id}/group`, { method: 'PUT', body: { group_id: destination } }),
    onSuccess: (_result, { id }) => {
      setSelectedSource('')
      void client.invalidateQueries({ queryKey: ['projects'] })
      void client.invalidateQueries({ queryKey: ['project', id] })
      void client.invalidateQueries({ queryKey: ['project-groups'] })
      void client.invalidateQueries({ queryKey: ['dashboard'] })
    },
  })

  const promote = useMutation({
    mutationFn: (id) => api(`/project-groups/${encodeURIComponent(groupId)}/releases/${encodeURIComponent(id)}/promote`, { method: 'POST' }),
    onSuccess: (_data, id) => {
      setPromotion(null)
      setQueued(id)
      return client.invalidateQueries({ queryKey: ['project-groups', groupId] })
    },
  })
  const review = useMutation({
    mutationFn: (release) => api(`/project-groups/${encodeURIComponent(groupId)}/releases/${encodeURIComponent(release.id)}/approval`, {
      body: { policy_revision: release.policy_revision, ...(flagObservation ? { checkgate_observation: flagObservation } : {}) },
    }),
    onSuccess: async () => {
      await query.refetch()
      void client.invalidateQueries({ queryKey: ['approval-history', groupId] })
      setApproval(null)
    },
  })
  function closeReview() {
    if (review.isPending) return
    setApproval(null)
    review.reset()
  }

  function closePromotion() {
    if (promote.isPending) return
    setPromotion(null)
    promote.reset()
  }

  const reject = useMutation({
    mutationFn: (reason) => api(`/project-groups/${encodeURIComponent(groupId)}/releases/${encodeURIComponent(rejection.id)}/reject-approval`, {
      body: { policy_revision: rejection.policy_revision, reason },
    }),
    onSuccess: async () => {
      await query.refetch()
      void client.invalidateQueries({ queryKey: ['approval-history', groupId] })
      setRejection(null)
    },
  })
  function closeRejection() {
    setRejection(null)
    reject.reset()
  }

  const renewApproval = useMutation({
    mutationFn: (id) => api(`/project-groups/${encodeURIComponent(groupId)}/releases/${encodeURIComponent(id)}/renew-approval`, { method: 'POST' }),
    onSuccess: async () => {
      setQueued(null)
      await query.refetch()
      void client.invalidateQueries({ queryKey: ['approval-history', groupId] })
    },
  })
  const projectLoaded = query.isSuccess
  useEffect(() => {
    if (!projectLoaded || !['#project-releases', '#kubernetes-approvals', '#approval-history-panel'].includes(hash)) return
    const frame = requestAnimationFrame(() => document.getElementById(hash.slice(1))?.scrollIntoView({ block: 'start' }))
    return () => cancelAnimationFrame(frame)
  }, [groupId, hash, projectLoaded])

  if (query.isLoading) return <LoadingState label="Loading project" />
  if (query.error) return <ErrorState error={query.error} retry={query.refetch} />
  const { project, sources: projectSources, environments, recent_releases: releases, role } = query.data
  const canManageAccess = canManage || role === 'admin'
  const canPromote = canManage || role === 'operator' || role === 'admin'
  const ungrouped = (sources.data?.items || []).filter((source) => !source.group_id && source.status !== 'pending_deletion')
  const importUrl = `/projects/import?group=${encodeURIComponent(groupId)}`

  return <div className="space-y-6">
    <header>
      <Link to="/projects" className="mb-3 inline-flex min-h-9 items-center gap-2 text-sm text-muted hover:text-foreground"><ArrowLeft className="size-4" aria-hidden="true" />Projects</Link>
      <div className="flex flex-wrap items-start justify-between gap-4">
        <div className="min-w-0">
          <h1 className="break-words text-4xl font-semibold tracking-tight">{project.name}</h1>
          {role && <p className="mt-2 text-sm font-medium capitalize text-accent-strong">{role}</p>}
          {project.description && <p className="mt-2 max-w-[70ch] break-words text-sm text-muted">{project.description}</p>}
        </div>
        {!demo && <div className="flex flex-wrap gap-2">
          <Button variant="secondary" aria-expanded={showHistory} aria-controls="approval-history-panel" onClick={toggleHistory}>Approval history</Button>
          {canManageAccess && <Button variant="secondary" aria-expanded={showAccess} aria-controls="project-access-panel" onClick={() => setShowAccess(!showAccess)}>Project access</Button>}
          {canManage && <>
          <Button variant="secondary" onClick={() => setEditing(true)}>Project settings</Button>
          <Button variant="secondary" aria-expanded={showVariables} aria-controls="project-variable-panel" onClick={() => setShowVariables(!showVariables)}>Project variables</Button>
          <Link to={importUrl} className="inline-flex min-h-[var(--control-md)] items-center gap-2 rounded-[var(--radius-sm)] border border-accent bg-accent px-4 text-sm font-semibold text-accent-ink hover:border-accent-strong hover:bg-accent-strong"><Plus className="size-4" aria-hidden="true" />Add repository</Link>
          </>}
        </div>}
      </div>
    </header>
    <div id="project-variable-panel" hidden={!showVariables}>
      {showVariables && <ScopedVariables scope="project-group" ownerId={groupId} title="Project variables" />}
    </div>

    {!demo && <div id="approval-history-panel" hidden={!showHistory}>
      {showHistory && <ApprovalHistory key={groupId} groupId={groupId} />}
    </div>}

    {canManageAccess && <div id="project-access-panel" hidden={!showAccess}>
      {showAccess && <ProjectAccess key={groupId} groupId={groupId} installationOwner={canManage} />}
    </div>}

    {canManage && auth.bootstrap?.bundled_runtimes && <div className="space-y-2">
      <ProjectK3s key={groupId} groupId={groupId} />
      <Link to="/destinations#bundled-host-capacity" className="inline-flex min-h-9 items-center text-sm font-medium text-accent-strong underline">Check host capacity</Link>
    </div>}

    <section className="space-y-3" aria-labelledby="project-sources">
      <h2 id="project-sources" className="text-lg font-semibold">Repositories and images</h2>
      {projectSources.length > 0 ? <div className="divide-y rounded-[var(--radius-lg)] border bg-surface">
        {projectSources.map((source) => <article key={source.id} className="flex flex-wrap items-center justify-between gap-3 px-4 py-3">
          <div className="min-w-0">
            {member ? <h3 className="break-all font-semibold">{source.name}</h3> : <Link to={`/projects/${source.id}`} className="inline-flex min-h-8 items-center break-all font-semibold hover:text-accent-strong">{source.name}</Link>}
            <p className="break-all font-mono text-xs text-muted">{source.repository.provider === 'oci' ? source.source_strategy?.image : `${source.repository.owner}/${source.repository.name}`}</p>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <Status value={source.last_release_status || source.status} />
            {!member && <Link className={linkClass} to={`/projects/${source.id}/environments`}>Environments</Link>}
            {!publicDemo && !member && <Link className={linkClass} to={`/projects/${source.id}/settings`}>Settings</Link>}
            {canManage && source.status !== 'pending_deletion' && <Button size="sm" variant="ghost" disabled={move.isPending} onClick={() => move.mutate({ id: source.id, destination: null })}>Ungroup<span className="sr-only"> {source.name}</span></Button>}
          </div>
        </article>)}
      </div> : <EmptyState icon={FolderGit2} title="No sources yet" description="Add a repository or container image to deploy it from this project." />}
      {move.error && <ErrorState error={move.error} />}
      {canManage && ungrouped.length > 0 && <Card className="grid items-end gap-3 sm:grid-cols-[minmax(0,1fr)_auto]">
        <SelectField label="Ungrouped source" value={selectedSource} onChange={setSelectedSource} options={ungrouped.map((source) => ({ value: source.id, label: source.name }))} />
        <Button variant="secondary" loading={move.isPending} disabled={!selectedSource} onClick={() => move.mutate({ id: selectedSource, destination: groupId })}>Add existing source</Button>
      </Card>}
    </section>

    {environments.length > 0 && <section className="space-y-3" aria-labelledby="project-environments">
      <h2 id="project-environments" className="text-lg font-semibold">Environments</h2>
      <div className="divide-y rounded-[var(--radius-lg)] border bg-surface">
        {environments.map((environment) => <article key={environment.id} className="flex flex-wrap items-center justify-between gap-3 px-4 py-3">
          <div className="min-w-0">
            <h3 className="break-words text-sm font-semibold">{environment.name} <span className="font-normal text-muted">· {environment.project_name}</span></h3>
            <p className="mt-1 break-all font-mono text-xs text-muted">{environment.branch_pattern}</p>
            <CheckGateLink connection={environment.checkgate} />
          </div>
          <div className="flex flex-wrap gap-2">
            {Number(environment.required_reviewers) > 0 && <span className="inline-flex items-center text-xs text-muted">
              {environment.required_reviewers} required {Number(environment.required_reviewers) === 1 ? 'approval' : 'approvals'}
            </span>}
            {canManage && environment.required_reviewers != null && <Button variant="secondary" size="sm" onClick={() => setRuleEnvironment(environment)}>Approval rule</Button>}
            {!publicDemo && !member && <>
              <Link className={linkClass} to={`/projects/${environment.project_id}/environments?edit=${encodeURIComponent(environment.id)}`}>Branch settings</Link>
              <Link className={linkClass} to={`/projects/${environment.project_id}/secrets?environment=${encodeURIComponent(environment.id)}`}>Variables</Link>
            </>}
            {!member && environment.runtime_engine === 'kubernetes' && <Link className={linkClass} to={`/clusters?plan=true&environment=${encodeURIComponent(environment.id)}`}>{publicDemo ? 'Preview deployment' : 'Review deployment'}</Link>}
          </div>
        </article>)}
      </div>
    </section>}

    {!demo && environments.some((environment) => environment.runtime_engine === 'kubernetes' && Number(environment.required_reviewers) > 0) &&
      <KubernetesApprovals key={groupId} groupId={groupId} canResubmit={canManage} />}

    {releases.length > 0 && <section id="project-releases" className="space-y-3" aria-labelledby="project-releases-title">
      <h2 id="project-releases-title" className="text-lg font-semibold">Recent releases</h2>
      {renewApproval.error && <ErrorState error={renewApproval.error} />}
      <div className="divide-y rounded-[var(--radius-lg)] border bg-surface">
        {releases.map((release) => {
          const content = <>
            <span className="min-w-0">
              <span className="block break-words text-sm font-semibold">{release.project_name} / {release.environment_name}</span>
              <span className="mt-1 block font-mono text-xs text-muted">{shortSha(release.commit_sha)} / {formatTime(release.created_at)}</span>
            </span>
            <Status value={release.status} />
          </>
          const row = 'flex min-h-14 flex-wrap items-center justify-between gap-3 px-4 py-3'
          const protectedRelease = release.status === 'ready' && (release.required_reviewers > 0 || release.approval_rejected)
          const detail = `/projects/${release.project_id}/releases/${release.id}`
          if (!member && !protectedRelease && !release.checkgate) return <Link className={`${row} hover:bg-surface-raised`} key={release.id} to={detail}>{content}</Link>
          return <div className={row} key={release.id}>{content}
            <div className="flex flex-wrap items-center gap-2">
              <CheckGateLink connection={release.checkgate} />
              {!member && !protectedRelease && <Link className={linkClass} to={detail}>Release details</Link>}
              {protectedRelease && <>
                {release.approval_expired || release.approval_rejected ? <>
                  <span className="text-xs font-medium text-warning">{release.approval_rejected ? 'Deployment rejected' : 'Approval expired'}</span>
                  {canManage && release.required_reviewers > 0 && <Button size="sm" variant="secondary" disabled={renewApproval.isPending}
                    onClick={() => renewApproval.mutate(release.id)}>Request fresh approval</Button>}
                </> : <>
                  <span className="text-xs text-muted">{release.approval_count} of {release.required_reviewers} approvals</span>
                  {release.approval_expires_at && <span className="text-xs text-muted">Expires {formatTime(release.approval_expires_at * 1000)}</span>}
                  {(canManage || role === 'admin') && !release.approved && !release.can_approve && <span className="text-xs text-muted">Another reviewer must approve</span>}
                  {release.approved ? <span className="text-xs text-muted">You approved</span> :
                    release.can_approve && <Button size="sm" variant="secondary" onClick={() => { setFlagObservation(null); setApproval(release) }}>Approve release</Button>}
                  {release.can_reject && <Button size="sm" variant="secondary" onClick={() => setRejection(release)}>Reject release</Button>}
                </>}
                {!member && <Link className={linkClass} to={detail}>Release details</Link>}
              </>}
              {canPromote && release.can_promote && <Button size="sm" variant="secondary" disabled={queued === release.id} onClick={() => setPromotion(release)}>
                {queued === release.id ? 'Promotion queued' : 'Promote release'}
              </Button>}
            </div>
            {protectedRelease && release.checkgate && <div className="basis-full">
              <CheckGateReview environmentId={release.environment_id} connection={release.checkgate} />
            </div>}
          </div>
        })}
      </div>
    </section>}

    {promotion && canPromote && <Dialog open title="Promote release?" onClose={closePromotion}
      description={`Send ${shortSha(promotion.commit_sha)} to ${promotion.environment_name}. This can switch live traffic.`}
      actions={<>
        <Button variant="secondary" disabled={promote.isPending} onClick={closePromotion}>Cancel</Button>
        <Button loading={promote.isPending} onClick={() => promote.mutate(promotion.id)}>Promote release</Button>
      </>}>
      {promote.error && <ErrorState error={promote.error} />}
    </Dialog>}
    {ruleEnvironment && canManage && <ApprovalRuleDialog environment={ruleEnvironment} groupId={groupId} onClose={() => setRuleEnvironment(null)} refresh={query.refetch} />}
    {approval && (canManage || role === 'admin') && <Dialog open title="Approve deployment?" onClose={closeReview}
      description={`Approve revision ${shortSha(approval.commit_sha)} for ${approval.environment_name}. Promotion can switch live traffic once the rule is met.`}
      actions={<>
        <Button variant="secondary" disabled={review.isPending} onClick={closeReview}>Cancel</Button>
        <Button loading={review.isPending} onClick={() => review.mutate(approval)}>Approve release</Button>
      </>}>
      <CheckGateReview environmentId={approval.environment_id} connection={approval.checkgate}
        review={{ id: approval.id, runtime: 'docker', policyRevision: approval.policy_revision }} onObservation={setFlagObservation} />
      {review.error && <ErrorState error={review.error} />}
      <ReleaseComparison id={approval.id} />
    </Dialog>}
    {rejection && <RejectDeploymentDialog target={`${rejection.project_name} / ${rejection.environment_name} / ${shortSha(rejection.commit_sha)}`}
      pending={reject.isPending} error={reject.error} onClose={closeRejection} onReject={(reason) => reject.mutate(reason)} />}
    {editing && <ProjectGroupForm project={project} onClose={closeSettings} onSaved={closeSettings} />}
  </div>
}
