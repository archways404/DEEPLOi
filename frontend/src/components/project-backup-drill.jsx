import { useMutation } from '@tanstack/react-query'
import { api } from '../lib/api'
import { Button, ErrorState } from './ui'

export function ProjectBackupDrillButton({ path, backup, disabled, onQueued }) {
  const drill = useMutation({
    mutationFn: () => api(`${path}/${backup.id}/drill`, { method: 'POST' }),
    onSuccess: onQueued,
  })

  return <div className="space-y-2">
    <Button size="sm" variant="secondary" disabled={disabled}
      loading={drill.isPending} onClick={() => drill.mutate()}>Run restore drill</Button>
    {drill.error && <ErrorState error={drill.error} />}
  </div>
}
