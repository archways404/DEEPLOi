import { useId, useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { useAuth } from '../app/providers'
import { api } from '../lib/api'
import { formatTime, shortSha } from '../lib/utils'
import { Button, Card, Dialog, ErrorState, Input, LoadingState, SelectField, Status } from './ui'

export function BranchPreviewEnvironments({ project, environments }) {
  const localK3s = useAuth().bootstrap?.local_k3s
  const [open, setOpen] = useState(false)
  const [editing, setEditing] = useState(false)
  const [closing, setClosing] = useState(null)
  const client = useQueryClient()
  const key = ['branch-previews', project.id]
  const path = `/projects/${encodeURIComponent(project.id)}/branch-previews`
  const query = useQuery({ queryKey: key, queryFn: () => api(path), enabled: open, refetchInterval: open ? 5000 : false })
  const expire = useMutation({
    mutationFn: (id) => api(`${path}/${encodeURIComponent(id)}`, { method: 'DELETE' }),
    onSuccess: async () => { await client.invalidateQueries({ queryKey: key }); setClosing(null) },
  })
  const retryReview = useMutation({
    mutationFn: ({ id, review_job_id }) => api(
      `${path}/${encodeURIComponent(id)}/reviews/${encodeURIComponent(review_job_id)}/retry`, { method: 'POST' },
    ),
    onSettled: async (_data, _error, { id }) => {
      await Promise.all([
        client.invalidateQueries({ queryKey: key }),
        client.invalidateQueries({ queryKey: ['branch-reviews', id] }),
      ])
    },
  })
  const retryDeployment = useMutation({
    mutationFn: ({ id, failed_application_job_id }) => api(
      `${path}/${encodeURIComponent(id)}/deployments/${encodeURIComponent(failed_application_job_id)}/retry`, { method: 'POST' },
    ),
    onSettled: async (data) => {
      await client.invalidateQueries({ queryKey: key })
      if (data?.status === 'awaiting_approval') {
        await client.invalidateQueries({ queryKey: ['kubernetes-approvals', data.group_id] })
      }
    },
  })
  const github = project.repository?.provider === 'github'
  const dockerEligible = ['dockerfile', 'command'].includes(project.source_strategy?.kind)
  const templates = github ? environments.filter((item) => item.runtime_engine === 'kubernetes'
    ? localK3s && /^deplj-k3s-[0-9a-f]{32}$/.test(item.cluster_id || '')
    : dockerEligible) : []
  const eligible = templates.length > 0

  return <Card className="mb-5">
    <details onToggle={(event) => setOpen(event.currentTarget.open)}>
      <summary className="min-h-11 cursor-pointer py-2 text-base font-semibold">Branch previews</summary>
      {open && <div className="space-y-4 pt-3">
        {query.isPending ? <LoadingState label="Loading branch previews" />
          : query.error ? <ErrorState error={query.error} retry={query.refetch} />
          : <>
            <div className="flex flex-wrap items-center justify-between gap-3">
              {query.data.settings
                ? <p className="break-all text-sm text-muted"><code>{query.data.settings.branch_prefix}*</code> / {query.data.settings.ttl_hours} hours after a new revision</p>
                : <p className="text-sm text-muted">Automatic previews are disabled.</p>}
              {(eligible && templates.length > 0 || query.data.settings) && <Button variant="secondary" size="sm" onClick={() => setEditing(true)}>Configure previews</Button>}
            </div>
            {!eligible && <p className="text-sm text-muted">Previews require a GitHub source and either a Dockerfile or command environment, or an environment assigned to Local k3s.</p>}
            {query.data.items.length === 0 ? <p className="text-sm text-muted">No branch previews yet.</p>
              : <ul aria-label="Branch preview environments" className="divide-y rounded border">
                {query.data.items.map((item) => {
                  const cleanupFailed = ['failed', 'canceled'].includes(item.cleanup_status)
                  const expiring = Boolean(item.cleanup_status) || item.expiring
                  const retriedDeployment = retryDeployment.variables?.id === item.id
                    && retryDeployment.variables?.failed_application_job_id === item.failed_application_job_id
                  const awaitingApproval = retriedDeployment && retryDeployment.data?.status === 'awaiting_approval'
                  return <li key={item.id} className="space-y-2 px-3 py-3">
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <span className="min-w-0 break-all font-mono text-sm">{item.pull_request_number ? `PR #${item.pull_request_number} / ` : ''}{item.branch}</span>
                      {cleanupFailed ? <span className="text-xs font-medium text-danger">Cleanup failed</span>
                        : expiring ? <span className="text-xs font-medium text-muted">Expiring</span>
                        : !item.pull_request_number && <Status value={item.release_status || 'queued'} />}
                    </div>
                    {item.pull_request_number && !expiring && <div className="grid gap-2 text-sm">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="text-muted">Commit review</span>
                        {item.preview_sha && <code title={item.preview_sha}>{shortSha(item.preview_sha)}</code>}
                        <Status value={item.review_status === 'succeeded' ? 'ready' : item.review_status || 'queued'} />
                      </div>
                      {item.review_status === 'failed' && item.review_error && <p className="break-words text-xs text-danger">{item.review_error}</p>}
                      {item.application_status && <div className="flex flex-wrap items-center gap-2">
                        <span className="text-muted">Deployment</span>
                        {item.application_sha && <code title={item.application_sha}>{shortSha(item.application_sha)}</code>}
                        <Status value={item.application_status} />
                      </div>}
                      {item.application_status === 'failed' && item.application_error &&
                        <p className="break-words text-xs text-danger">{item.application_error}</p>}
                    </div>}
                    <p className="text-xs tabular-nums text-muted">Expires {formatTime(item.expires_at * 1000)}</p>
                    <div className="flex flex-wrap items-center gap-3">
                      {!expiring && item.host_address && item.host_port && <a className="inline-flex min-h-8 items-center text-sm font-medium text-accent-strong underline" href={`http://${item.host_address}:${item.host_port}`} target="_blank" rel="noopener noreferrer">Open preview</a>}
                      {!expiring && item.preview_url && <a className="inline-flex min-h-8 items-center text-sm font-medium text-accent-strong underline"
                        href={item.preview_url} target="_blank" rel="noopener noreferrer">Open HTTPS preview</a>}
                      {!expiring && item.pull_request_number && <Link className="inline-flex min-h-8 items-center text-sm font-medium text-accent-strong underline"
                        to={`/clusters?plan=true&preview=${encodeURIComponent(item.id)}`}>Review Kubernetes preview</Link>}
                      {!expiring && item.pull_request_number && item.review_status === 'failed' && item.review_job_id &&
                        <Button size="sm" variant="secondary" disabled={retryReview.isPending}
                          loading={retryReview.isPending && retryReview.variables?.id === item.id}
                          onClick={() => retryReview.mutate(item)}>Retry review</Button>}
                      {!expiring && item.pull_request_number && item.failed_application_job_id && !awaitingApproval &&
                        <Button size="sm" variant="secondary" disabled={retryDeployment.isPending}
                          loading={retryDeployment.isPending && retriedDeployment}
                          onClick={() => retryDeployment.mutate(item)}>Retry deployment</Button>}
                      {item.release_id && <Link className="inline-flex min-h-8 items-center text-sm font-medium text-accent-strong underline" to={`/projects/${project.id}/releases/${item.release_id}`}>Open release</Link>}
                      {(!expiring || cleanupFailed) && <Button size="sm" variant="secondary" onClick={() => { expire.reset(); setClosing(item) }}>{cleanupFailed ? 'Retry cleanup' : 'Expire preview'}</Button>}
                    </div>
                    {retryReview.error && retryReview.variables?.id === item.id && <ErrorState error={retryReview.error} />}
                    {retryDeployment.error && retryDeployment.variables?.id === item.id && <ErrorState error={retryDeployment.error} />}
                    {!expiring && awaitingApproval && <p role="status" className="text-sm text-muted">
                      Retry awaiting approval.{' '}
                      <Link className="text-accent-strong underline"
                        to={`/projects/groups/${encodeURIComponent(retryDeployment.data.group_id)}#kubernetes-approvals`}>Open project approvals</Link>
                    </p>}
                  </li>
                })}
              </ul>}
          </>}
      </div>}
    </details>
    {editing && <PreviewSettings path={path} current={query.data.settings} templates={templates} eligible={eligible}
      onClose={() => setEditing(false)} onSaved={async () => { await client.invalidateQueries({ queryKey: key }); setEditing(false) }} />}
    {closing && <Dialog open destructive title="Clean up branch preview" description={closing.pull_request_number ? `Delete the dedicated preview namespace and its data for PR #${closing.pull_request_number}?` : `Remove the disposable runtime and release history for ${closing.branch}?`}
      onClose={() => { if (!expire.isPending) setClosing(null) }}
      actions={<><Button variant="secondary" disabled={expire.isPending} onClick={() => setClosing(null)}>Cancel</Button>
        <Button variant="danger" loading={expire.isPending} onClick={() => expire.mutate(closing.id)}>Schedule cleanup</Button></>}>
      {expire.error && <ErrorState error={expire.error} />}
    </Dialog>}
  </Card>
}

function PreviewSettings({ path, current, templates, eligible, onClose, onSaved }) {
  const id = useId()
  const [form, setForm] = useState({
    enabled: Boolean(current), template_id: current?.template_id || templates[0]?.id || '',
    branch_prefix: current?.branch_prefix || 'preview/', ttl_hours: current?.ttl_hours || 24,
  })
  const save = useMutation({
    mutationFn: () => api(path, { method: 'PUT', body: { ...form, ttl_hours: Number(form.ttl_hours) } }),
    onSuccess: onSaved,
  })
  const kubernetes = templates.find((item) => item.id === form.template_id)?.runtime_engine === 'kubernetes'
  return <Dialog open title="Configure branch previews" description={kubernetes
    ? 'Signed events for same-repository pull requests prepare a review. Applying provisions a disposable Local k3s namespace. Closing the PR or reaching its lifetime cleans up that namespace and its data.'
    : 'Signed GitHub pushes to matching branches start disposable releases. Preview releases start with an empty variable set and use direct Docker ports.'}
    onClose={() => { if (!save.isPending) onClose() }}
    actions={<><Button variant="secondary" disabled={save.isPending} onClick={onClose}>Cancel</Button>
      <Button type="submit" form={id} loading={save.isPending} disabled={form.enabled && (!eligible || !form.template_id)}>Save preview settings</Button></>}>
    <form id={id} className="space-y-4" onSubmit={(event) => { event.preventDefault(); if (!save.isPending) save.mutate() }}>
      <label className="flex min-h-11 items-center gap-2 text-sm"><input type="checkbox" className="size-5" checked={form.enabled}
        onChange={(event) => setForm({ ...form, enabled: event.target.checked })} disabled={save.isPending || (!eligible && !form.enabled)} />Enable automatic previews</label>
      {form.enabled && <>
        <SelectField label="Use placement from" value={form.template_id} onChange={(template_id) => setForm({ ...form, template_id })}
          options={templates.map(({ id, name }) => ({ value: id, label: name }))} disabled={save.isPending} />
        <Input label="Branch prefix" value={form.branch_prefix} onChange={(event) => setForm({ ...form, branch_prefix: event.target.value })} maxLength={80}
          hint="For example, preview/ matches preview/my-change." required disabled={save.isPending} />
        <Input label="Lifetime (hours)" type="number" min={1} max={168} value={form.ttl_hours}
          onChange={(event) => setForm({ ...form, ttl_hours: event.target.value })} required disabled={save.isPending} />
      </>}
      {save.error && <ErrorState error={save.error} />}
    </form>
  </Dialog>
}
