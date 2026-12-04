import { useState } from 'react'
import { Button, Dialog, ErrorState, Textarea } from './ui'

export function RejectDeploymentDialog({ target, pending, error, onClose, onReject }) {
  const [reason, setReason] = useState('')
  const cleanReason = reason.trim()
  const valid = cleanReason.length > 0 && Array.from(cleanReason).length <= 500

  return <Dialog open destructive title="Reject deployment?" description={target}
    onClose={() => { if (!pending) onClose() }}
    actions={<>
      <Button variant="secondary" disabled={pending} onClick={onClose}>Cancel</Button>
      <Button variant="danger" loading={pending} disabled={!valid} onClick={() => onReject(cleanReason)}>Reject deployment</Button>
    </>}>
    <div className="space-y-3">
      <Textarea label="Reason for rejection" value={reason} onChange={(event) => setReason(event.target.value)} disabled={pending}
        hint="Up to 500 characters. This reason is recorded in project approval history." />
      {error && <ErrorState error={error} />}
    </div>
  </Dialog>
}
