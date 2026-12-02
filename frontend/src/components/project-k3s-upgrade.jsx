import { useState } from 'react'
import { useMutation } from '@tanstack/react-query'
import { api } from '../lib/api'
import { Button, Dialog, ErrorState } from './ui'

export function ProjectK3sUpgrade({ path, data, onChange, running, disabled }) {
  const [review, setReview] = useState(null)
  const [confirmed, setConfirmed] = useState(false)
  const upgrade = useMutation({
    mutationFn: () => api(`${path}/upgrade`, {
      method: 'POST', body: { ...review, confirmed },
    }),
    onSuccess: async () => {
      await onChange()
      setReview(null)
    },
  })

  function close() {
    if (upgrade.isPending) return
    setReview(null)
    upgrade.reset()
  }

  if (!data?.runtime_image) return null
  return <section className="space-y-2 border-t pt-4" aria-labelledby="project-k3s-upgrade-title">
    <div className="flex flex-wrap items-start justify-between gap-3">
      <div className="min-w-0">
        <h3 id="project-k3s-upgrade-title" className="text-sm font-semibold">k3s version</h3>
        <p className="mt-1 break-all font-mono text-xs text-muted">{data.runtime_image.split('@')[0]}</p>
      </div>
      {data.upgrade_available && <Button size="sm" variant="secondary"
        disabled={!running || !data.image || disabled}
        onClick={() => {
          upgrade.reset()
          setConfirmed(false)
          setReview({ current: data.runtime_image, target: data.upgrade_target })
        }}>Review k3s upgrade</Button>}
    </div>
    {!data.upgrade_target && <p className="text-xs text-muted">Configure a pinned k3s upgrade image in the bundled stack to offer an upgrade here.</p>}
    {data.upgrade_target && !data.upgrade_available && <p className="text-xs text-muted">The configured target is not a newer patch or adjacent minor for this cluster.</p>}
    {data.upgrade_available && (!running || !data.image) &&
      <p className="text-xs text-muted">Start the cluster and configure its backup age key before upgrading.</p>}
    <Dialog open={Boolean(review)} onClose={close} title="Upgrade this project k3s cluster?"
      description="This stops the project cluster while DEPLj creates a recovery copy and verifies the upgraded cluster."
      destructive actions={<>
        <Button variant="secondary" disabled={upgrade.isPending} onClick={close}>Cancel</Button>
        <Button variant="danger" loading={upgrade.isPending} disabled={!confirmed}
          onClick={() => upgrade.mutate()}>Upgrade k3s</Button>
      </>}>
      {review && <div className="space-y-3 text-sm text-muted">
        <p>Current image <code className="block break-all">{review.current}</code></p>
        <p>Target image <code className="block break-all">{review.target}</code></p>
        <p>Keep enough disk space for the encrypted recovery copy and the staged volumes. Back up external storage separately.</p>
        <label className="flex min-h-10 items-center gap-2 text-sm text-foreground">
          <input type="checkbox" checked={confirmed} onChange={(event) => setConfirmed(event.target.checked)} />
          I have reviewed the target and can stop this cluster now.
        </label>
      </div>}
      {upgrade.error && <div className="mt-3"><ErrorState error={upgrade.error} /></div>}
    </Dialog>
  </section>
}
