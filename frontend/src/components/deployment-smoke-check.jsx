import { useState } from 'react'
import { useMutation, useQuery } from '@tanstack/react-query'
import { api } from '../lib/api'
import { formatTime } from '../lib/utils'
import { Button, Dialog, ErrorState, Input, Status } from './ui'

export function SmokeCheckSettings({ environment, onClose }) {
  const path = `/environments/${encodeURIComponent(environment.id)}/smoke-check`
  const config = useQuery({ queryKey: ['environment-smoke-check', environment.id], queryFn: () => api(path), gcTime: 0 })
  const [draft, setDraft] = useState(null)
  const url = draft ?? config.data?.url ?? ''
  const save = useMutation({
    mutationFn: () => api(path, { method: 'PUT', body: { url: url.trim() || null } }),
    onSuccess: onClose,
  })
  return <Dialog open title="Post-deploy smoke check" description={environment.name}
    onClose={() => { if (!save.isPending) onClose() }}
    actions={<>
      <Button variant="secondary" disabled={save.isPending} onClick={onClose}>Cancel</Button>
      <Button loading={save.isPending} disabled={!config.isSuccess} onClick={() => save.mutate()}>Save check</Button>
    </>}>
    {config.isPending ? <p role="status">Loading smoke check…</p> : config.error ? <ErrorState error={config.error} retry={config.refetch} /> : <div className="space-y-3">
      <Input label="Endpoint URL" type="url" value={url} onChange={(event) => setDraft(event.target.value)} disabled={save.isPending}
        placeholder="https://app.example.com/health" hint="Use an endpoint that returns HTTP 2xx. Leave blank to disable the check." />
      <p className="text-sm text-muted">DEEPLOi runs this check after a successful rollout and records the result on the deployment.</p>
      {save.error && <ErrorState error={save.error} />}
    </div>}
  </Dialog>
}

export function SmokeCheckResult({ check }) {
  if (!check) return null
  return <div className="flex flex-wrap items-center gap-2 rounded-[var(--radius-sm)] border bg-surface-inset px-3 py-2 text-xs">
    <strong>Post-deploy smoke check</strong><Status value={check.status === 'passed' ? 'succeeded' : check.status} />
    {check.http_status && <span className="font-mono">HTTP {check.http_status}</span>}
    {check.detail && <span className="text-muted">{check.detail}</span>}
    {check.checked_at && <span className="text-muted">{formatTime(check.checked_at)}</span>}
  </div>
}
