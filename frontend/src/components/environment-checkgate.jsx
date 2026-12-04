import { useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { ExternalLink } from 'lucide-react'
import { api, queries } from '../lib/api'
import { Button, Dialog, ErrorState, LoadingState, SelectField } from './ui'

export function CheckGateLink({ connection }) {
  if (!connection?.dashboard_url) return null
  return <span className="inline-flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1">
    <a className="inline-flex min-h-[var(--control-sm)] min-w-0 items-center gap-1.5 text-xs font-semibold text-accent-strong underline underline-offset-2"
      href={connection.dashboard_url} target="_blank" rel="noreferrer">
      <span className="break-all">CheckGate flags for {connection.name}</span>
      <ExternalLink className="size-3.5 shrink-0" aria-hidden="true" />
      <span className="sr-only"> (opens in a new tab)</span>
    </a>
    {connection.status !== 'connected' && <span className="text-xs text-warning">Connection needs a test</span>}
  </span>
}

export function EnvironmentCheckGateDialog({ environment, projectId, onClose }) {
  const client = useQueryClient()
  const original = environment.checkgate?.integration_id || ''
  const [selected, setSelected] = useState(original)
  const connections = useQuery({ queryKey: ['integrations'], queryFn: queries.integrations, staleTime: 0 })
  const eligible = connections.data?.items.filter((item) =>
    item.kind === 'checkgate' && item.status === 'connected' && item.checkgate_environment_id) || []
  const currentEligible = eligible.some((item) => item.id === original)
  const options = [
    { value: '', label: 'No connection' },
    ...eligible.map((item) => ({ value: item.id, label: item.name, detail: item.checkgate_environment_id })),
  ]
  if (original && !currentEligible) options.push({ value: original, label: environment.checkgate.name })
  const save = useMutation({
    mutationFn: () => api(`/environments/${encodeURIComponent(environment.id)}/checkgate`, {
      method: 'PUT', body: { integration_id: selected || null },
    }),
    onSuccess: async () => {
      const keys = [['environments', projectId], ['all-environments'], ['project-groups'], ['release'], ['kubernetes-approvals']]
      await Promise.all(keys.map((queryKey) => client.invalidateQueries({ queryKey })))
      onClose()
    },
  })
  return <Dialog open title="Link CheckGate environment" description={environment.name}
    onClose={() => { if (!save.isPending) onClose() }}
    actions={<>
      <Button variant="secondary" disabled={save.isPending} onClick={onClose}>Cancel</Button>
      <Button loading={save.isPending} disabled={selected === original || (selected !== '' && !eligible.some((item) => item.id === selected))}
        onClick={() => save.mutate()}>Save link</Button>
    </>}>
    <div className="grid gap-3">
      {connections.isPending ? <LoadingState label="Loading CheckGate connections" /> : <>
        {connections.error && <ErrorState error={connections.error} retry={connections.refetch} />}
        <SelectField label="CheckGate connection" value={selected} onChange={setSelected} options={options} disabled={save.isPending} />
        {eligible.length === 0 && !connections.error && <p className="text-sm text-muted">
          Test an environment SDK key in <Link className="text-accent-strong underline" to="/integrations">Integrations</Link> to make its connection available here.
        </p>}
      </>}
      <p className="text-sm text-muted">CheckGate opens with your last selected environment. Confirm it matches the connection before changing flags.</p>
      {save.error && <ErrorState error={save.error} />}
    </div>
  </Dialog>
}
