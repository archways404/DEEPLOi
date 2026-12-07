import { useState } from 'react'
import { useMutation, useQuery } from '@tanstack/react-query'
import { useNavigate } from 'react-router'
import { api, queries } from '../lib/api'
import { Button, Dialog, ErrorState, SelectField } from './ui'

export function EnvironmentPromotion({ projectId, release, onClose }) {
  const [target, setTarget] = useState('')
  const navigate = useNavigate()
  const environments = useQuery({ queryKey: ['environments', projectId], queryFn: () => queries.environments(projectId) })
  const eligible = (environments.data?.items || []).filter((item) => item.runtime_engine === 'docker' && item.id !== release.environment_id)
  const endpoint = `/releases/${release.id}/environment-promotion`
  const review = useQuery({
    queryKey: ['environment-promotion', release.id, target],
    queryFn: () => api(`${endpoint}?${new URLSearchParams({ environment_id: target })}`),
    enabled: Boolean(target),
    staleTime: Infinity,
    retry: false,
  })
  const queue = useMutation({
    mutationFn: () => api(endpoint, { body: { environment_id: target, confirmation: review.data.confirmation } }),
    onSuccess: ({ id }) => { onClose(); navigate(`/projects/${projectId}/releases/${id}`) },
    onError: () => review.refetch(),
  })
  const plan = review.data?.review
  return <Dialog open onClose={onClose} size="lg" title="Promote image to another environment"
    description="Stage the exact tested OCI image. The target release still passes readiness, approvals, and manual promotion."
    actions={<><Button variant="secondary" onClick={onClose}>Cancel</Button>
      <Button disabled={!plan || review.isFetching || Boolean(review.error)} loading={queue.isPending}
        onClick={() => queue.mutate()}>Queue target candidate</Button></>}>
    <div className="grid grid-cols-1 gap-4">
      {environments.error ? <ErrorState error={environments.error} /> :
        <SelectField label="Target environment" value={target} disabled={environments.isPending || queue.isPending}
          options={eligible.map(({ id, name }) => ({ value: id, label: name }))}
          placeholder={eligible.length ? 'Choose an environment' : 'No other Docker environments'}
          onChange={(id) => { queue.reset(); setTarget(id) }} />}
      {review.error && <ErrorState error={review.error} />}
      {queue.error && <ErrorState error={queue.error} />}
      {plan && !review.error && <section aria-label="Promotion review" className="grid grid-cols-1 gap-3 text-sm">
        <p><strong>{plan.source_environment}</strong> → <strong>{plan.target_environment}</strong></p>
        <p>{plan.target_destination} · container port {plan.runtime_port}</p>
        <code className="rounded-[var(--radius-sm)] bg-surface-inset p-3">{plan.image}</code>
        <p>Source smoke check: {plan.source_smoke_check?.status || 'No check recorded'}
          {plan.source_smoke_check?.http_status ? ` (HTTP ${plan.source_smoke_check.http_status})` : ''}</p>
        <h3 className="font-semibold">Variable differences</h3>
        <ul className="list-disc pl-5">{Object.entries(plan.variables).map(([name, item]) =>
          <li key={name}><code>{name}</code> · {item.change}{item.origin ? ` (${item.origin.replaceAll('_', ' ')})` : ''}</li>)}</ul>
        <h3 className="font-semibold">Target routes</h3>
        <ul className="list-disc pl-5">{plan.routes.map(([domain, path, tls]) =>
          <li key={domain + path}>{domain}{path} ({tls})</li>)}</ul>
      </section>}
    </div>
  </Dialog>
}
