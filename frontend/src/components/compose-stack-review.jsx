import { useState } from 'react'
import { useMutation } from '@tanstack/react-query'
import { api } from '../lib/api'
import { Button, Dialog, ErrorState, Textarea } from './ui'

export function ComposeStackReview({ onClose }) {
  const [compose, setCompose] = useState('')
  const [variables, setVariables] = useState('')
  const review = useMutation({
    mutationFn: () => api('/compose/review', {
      body: { compose, supplied_variables: variables.split(/\s+/).filter(Boolean) },
      cache: 'no-store',
    }),
  })

  return <Dialog open onClose={onClose} size="lg" title="Review a Portainer stack"
    description="Paste Compose YAML from Portainer to build a read-only migration checklist."
    actions={<><Button variant="secondary" onClick={onClose}>Close</Button><Button type="submit"
      form="compose-stack-review" disabled={!compose.trim()} loading={review.isPending}>Review stack</Button></>}>
    <form id="compose-stack-review" className="grid grid-cols-1 gap-4" onSubmit={(event) => {
      event.preventDefault()
      if (compose.trim() && !review.isPending) review.mutate()
    }}>
      <Textarea label="Compose YAML" value={compose} maxLength={128 * 1024} disabled={review.isPending}
        hint="Remove literal credentials before pasting. Keep variable references such as ${APP_PASSWORD}."
        onChange={(event) => { setCompose(event.target.value); review.reset() }} />
      <Textarea label="Variables already available" value={variables} maxLength={4096} disabled={review.isPending}
        hint="Optional. Enter variable names, one per line."
        onChange={(event) => { setVariables(event.target.value); review.reset() }} />
      {review.error && <ErrorState error={review.error} />}
      {review.data && <section aria-label="Stack migration checklist" className="grid grid-cols-1 gap-4">
        <h3 className="font-semibold">Migration checklist</h3>
        <div className="rounded-[var(--radius-sm)] border bg-surface-inset p-3 text-sm">
          <h4 className="font-semibold">Variables to check</h4>
          <p className="mt-1 text-muted">{review.data.variables_to_check.join(', ') || 'No additional references found.'}</p>
        </div>
        {review.data.stack_notes.map((note) => <p key={note} className="text-sm text-warning">{note}</p>)}
        {review.data.services.map((service) => <article key={service.name} className="rounded-[var(--radius-sm)] border p-3 text-sm">
          <h4 className="font-semibold">{service.name}</h4>
          <dl className="mt-2 grid gap-2 sm:grid-cols-3">
            <Inventory label="Published ports" entries={service.ports} />
            <Inventory label="Bind mounts" entries={service.bind_mounts} />
            <Inventory label="Named volumes" entries={service.named_volumes} />
          </dl>
          {service.notes.length > 0 && <ul className="mt-3 list-disc space-y-1 pl-5 text-muted">
            {service.notes.map((note) => <li key={note}>{note}</li>)}
          </ul>}
        </article>)}
      </section>}
    </form>
  </Dialog>
}

function Inventory({ label, entries }) {
  return <div className="min-w-0">
    <dt className="font-medium">{label}</dt>
    <dd className="mt-1 text-muted">{entries.length
      ? <ul className="space-y-1 font-mono text-xs">{entries.map((entry, index) => <li key={index}>{entry}</li>)}</ul>
      : 'None declared'}</dd>
  </div>
}
