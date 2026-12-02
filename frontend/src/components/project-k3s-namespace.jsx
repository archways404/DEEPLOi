import { useState } from 'react'
import { useMutation } from '@tanstack/react-query'
import { api } from '../lib/api'
import { Button, Dialog, ErrorState, Input } from './ui'

export function ProjectK3sNamespace({ path }) {
  const [open, setOpen] = useState(false)
  const [name, setName] = useState('')
  const prepare = useMutation({
    mutationFn: () => api(`${path}/namespaces`, { method: 'POST', body: { name: name.trim() } }),
  })

  function close() {
    if (prepare.isPending) return
    setOpen(false)
    setName('')
    prepare.reset()
  }

  return <>
    <Button variant="secondary" onClick={() => setOpen(true)}>Prepare namespace</Button>
    <Dialog open={open} onClose={close} title="Prepare a namespace"
      description="Create a namespace on this project’s dedicated cluster, then select it when configuring an environment."
      actions={<>
        <Button variant="secondary" disabled={prepare.isPending} onClick={close}>{prepare.data ? 'Done' : 'Cancel'}</Button>
        {!prepare.data && <Button type="submit" form="prepare-project-namespace"
          loading={prepare.isPending} disabled={!name.trim()}>Prepare namespace</Button>}
      </>}>
      {prepare.data ? <p role="status" className="text-sm text-muted">
        <code>{prepare.data.name}</code> is ready. Set it as the dedicated namespace in your environment’s Kubernetes placement.
      </p> : <form id="prepare-project-namespace" className="space-y-3" onSubmit={(event) => {
        event.preventDefault()
        if (name.trim() && !prepare.isPending) prepare.mutate()
      }}>
        <Input label="Namespace" value={name} onChange={(event) => setName(event.target.value)} maxLength={63}
          required placeholder="staging" hint="Use lowercase letters, digits, and hyphens. Choose a separate namespace for each environment." />
        {prepare.error && <ErrorState error={prepare.error} />}
      </form>}
    </Dialog>
  </>
}
