import { useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '../lib/api'
import { Button, Card, Dialog, ErrorState, Input, LoadingState, Textarea } from './ui'

export function ScopedVariables({ scope, ownerId, title }) {
  const [branchInput, setBranchInput] = useState('')
  const [branch, setBranch] = useState('')
  const path = `/variable-scopes/${scope}/${encodeURIComponent(ownerId)}`
  return <Card className="space-y-4">
    <h2 className="text-xl font-semibold">{title}</h2>
    <p className="text-sm text-muted">Defaults apply to every Docker environment in this scope. Enter an exact branch name to edit branch-specific values.</p>
    <form className="flex flex-wrap items-end gap-2" onSubmit={(event) => {
      event.preventDefault()
      setBranch(branchInput.trim().replace(/^refs\/heads\/(?=.)/, ''))
    }}>
      <div className="min-w-0 flex-1 basis-52"><Input label="Variable branch" value={branchInput} onChange={(event) => setBranchInput(event.target.value)} maxLength={256} placeholder="All branches (defaults)" /></div>
      <Button type="submit" variant="secondary">Open variable scope</Button>
    </form>
    <ScopeEditor key={branch} path={path} branch={branch} />
  </Card>
}

function ScopeEditor({ path, branch }) {
  const [name, setName] = useState('')
  const [value, setValue] = useState('')
  const [build, setBuild] = useState(false)
  const [removing, setRemoving] = useState(null)
  const client = useQueryClient()
  const suffix = branch ? `?branch=${encodeURIComponent(branch)}` : ''
  const key = ['scoped-variables', path, branch]
  const variables = useQuery({ queryKey: key, queryFn: () => api(path + suffix) })
  async function refresh() {
    await Promise.all([
      client.invalidateQueries({ queryKey: key }),
      client.invalidateQueries({ queryKey: ['effective-variables'] }),
    ])
  }
  const save = useMutation({
    gcTime: 0,
    mutationFn: () => api(`${path}/${encodeURIComponent(name)}${suffix}`, { method: 'PUT', body: { value, use_at_build: build } }),
    onSuccess: async () => { setName(''); setValue(''); setBuild(false); await refresh() },
  })
  const remove = useMutation({
    mutationFn: (name) => api(`${path}/${encodeURIComponent(name)}${suffix}`, { method: 'DELETE' }),
    onSuccess: async () => { setRemoving(null); await refresh() },
  })
  return <section className="space-y-4 border-t pt-4" aria-label="Selected variable scope">
    <h3 className="break-all font-semibold">{branch ? `Branch ${branch}` : 'Defaults'}</h3>
    {variables.isLoading ? <LoadingState label="Loading saved variables" /> : variables.error ? <ErrorState error={variables.error} retry={variables.refetch} /> : variables.data.items.length ? (
      <ul className="divide-y rounded border">{variables.data.items.map((item) => <li key={item.runtime_name} className="flex flex-wrap items-center justify-between gap-2 p-3">
        <span className="min-w-0 break-all font-mono text-sm">{item.runtime_name} <span className="font-sans text-xs text-muted">{item.use_at_build ? 'BuildKit secret' : 'Runtime'}</span></span>
        <div className="flex gap-2">
          <Button size="sm" variant="secondary" disabled={save.isPending} onClick={() => { save.reset(); setName(item.runtime_name); setValue(''); setBuild(item.use_at_build) }}>Replace<span className="sr-only"> {item.runtime_name}</span></Button>
          <Button size="sm" variant="ghost" onClick={() => { remove.reset(); setRemoving(item.runtime_name) }}>Remove<span className="sr-only"> {item.runtime_name}</span></Button>
        </div>
      </li>)}</ul>
    ) : <p className="text-sm text-muted">No values saved in this scope.</p>}
    <form className="grid gap-3" onSubmit={(event) => { event.preventDefault(); if (!save.isPending) save.mutate() }}>
      <Input label="Scoped variable name" value={name} onChange={(event) => setName(event.target.value)} pattern="[A-Za-z_][A-Za-z0-9_]{0,127}" maxLength={128} required autoComplete="off" disabled={save.isPending} />
      {build ? <Textarea label="Scoped variable value" value={value} onChange={(event) => setValue(event.target.value)} autoComplete="off" disabled={save.isPending} />
        : <Input label="Scoped variable value" type="password" value={value} onChange={(event) => setValue(event.target.value)} autoComplete="new-password" disabled={save.isPending} />}
      <label className="flex min-h-10 items-center gap-2 text-sm"><input type="checkbox" className="size-5" checked={build} onChange={(event) => setBuild(event.target.checked)} disabled={save.isPending} />Use as a BuildKit secret</label>
      {save.error && <ErrorState error={save.error} />}
      {save.isSuccess && <p role="status" className="text-sm text-success">Variable saved.</p>}
      <Button type="submit" className="w-fit" loading={save.isPending} disabled={!name || !variables.data}>Save scoped variable</Button>
    </form>
    <Dialog open={Boolean(removing)} onClose={() => setRemoving(null)} destructive title="Remove scoped variable"
      description={`Remove ${removing} from this scope for future releases?`}
      actions={<><Button variant="secondary" onClick={() => setRemoving(null)}>Cancel</Button><Button variant="danger" loading={remove.isPending} onClick={() => remove.mutate(removing)}>Remove variable</Button></>}>
      {remove.error && <ErrorState error={remove.error} />}
    </Dialog>
  </section>
}
