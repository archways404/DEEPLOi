import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../lib/api'
import { Button, Dialog, ErrorState, Input } from './ui'

export function DeploymentFreezeDialog({ environment, onClose }) {
  const client = useQueryClient()
  const [reason, setReason] = useState(environment.freeze?.reason ?? '')
  const [hours, setHours] = useState('')
  const save = useMutation({
    mutationFn: (body) => api(`/environments/${encodeURIComponent(environment.id)}/freeze`, { method: 'PUT', body }),
    onSuccess: async () => {
      await client.invalidateQueries({ queryKey: ['environments'] })
      onClose()
    },
  })
  const close = () => { if (!save.isPending) onClose() }

  return <Dialog open title={`Deployment freeze for ${environment.name}`} onClose={close}
    description="Hold Docker promotions and Kubernetes applies for this environment. Builds and reviews can continue."
    actions={<>
      <Button variant="secondary" disabled={save.isPending} onClick={close}>Cancel</Button>
      {environment.freeze && <Button variant="secondary" disabled={save.isPending} onClick={() => save.mutate({ reason: null })}>Lift freeze</Button>}
      <Button type="submit" form="deployment-freeze" loading={save.isPending} disabled={!reason.trim()}>Save freeze</Button>
    </>}>
    <form id="deployment-freeze" className="space-y-4" onSubmit={(event) => {
      event.preventDefault()
      save.mutate({ reason: reason.trim(), hours: hours === '' ? null : Number(hours) })
    }}>
      <Input label="Reason" value={reason} onChange={(event) => setReason(event.target.value)} maxLength={200} required />
      <Input label="Duration in hours" type="number" min={1} max={720} step={1} value={hours}
        onChange={(event) => setHours(event.target.value)} hint="Leave blank to keep the freeze until you lift it." />
      {save.error && <ErrorState error={save.error} />}
    </form>
  </Dialog>
}
