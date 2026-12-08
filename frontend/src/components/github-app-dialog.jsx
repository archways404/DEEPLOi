import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../lib/api'
import { Button, Dialog, ErrorState, Input, Textarea } from './ui'

export function GitHubAppDialog({ onClose }) {
  const client = useQueryClient()
  const [form, setForm] = useState({
    name: '', app_id: '', installation_id: '', owner: '', repository: '', private_key: '',
  })
  const connect = useMutation({
    gcTime: 0,
    mutationFn: () => api('/integrations/github/app', {
      method: 'POST',
      body: { ...form, app_id: Number(form.app_id), installation_id: Number(form.installation_id) },
    }),
    onSuccess: async () => {
      await client.invalidateQueries({ queryKey: ['integrations'] })
      onClose()
    },
  })
  function update(event) {
    const { name, value } = event.target
    setForm((current) => ({ ...current, [name]: value }))
  }
  const validIds = [form.app_id, form.installation_id].every((id) =>
    /^[1-9]\d*$/.test(id) && Number.isSafeInteger(Number(id)))
  const valid = validIds && [form.name, form.owner, form.repository, form.private_key].every((value) => value.trim())

  return <Dialog
    open
    title="Connect a GitHub App"
    description="Use a GitHub App installation with read-only Contents access to the selected repository. DEEPLOi exchanges the private key for a short-lived repository token."
    onClose={() => { if (!connect.isPending) onClose() }}
    actions={<>
      <Button variant="secondary" disabled={connect.isPending} onClick={onClose}>Cancel</Button>
      <Button loading={connect.isPending} disabled={!valid} type="submit" form="github-app-connect">Connect installation</Button>
    </>}
  >
    <form id="github-app-connect" className="space-y-4" onSubmit={(event) => {
      event.preventDefault()
      if (valid && !connect.isPending) connect.mutate()
    }}>
      <Input label="Connection name" name="name" value={form.name} onChange={update} maxLength={120} />
      <div className="grid gap-3 sm:grid-cols-2">
        <Input label="GitHub App ID" name="app_id" value={form.app_id} onChange={update} inputMode="numeric" />
        <Input label="Installation ID" name="installation_id" value={form.installation_id} onChange={update} inputMode="numeric" />
        <Input label="Repository owner" name="owner" value={form.owner} onChange={update} maxLength={100} />
        <Input label="Repository name" name="repository" value={form.repository} onChange={update} maxLength={100} />
      </div>
      <Textarea label="App private key" name="private_key" value={form.private_key} onChange={update}
        spellCheck={false} autoComplete="off" maxLength={8192} rows={5} className="font-mono" />
      {connect.error && <ErrorState error={connect.error} />}
    </form>
  </Dialog>
}
