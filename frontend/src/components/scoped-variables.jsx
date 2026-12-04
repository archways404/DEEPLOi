import { useRef, useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '../lib/api'
import { Button, Card, Dialog, ErrorState, Input, LoadingState, SelectField, Textarea } from './ui'
import { DockerVariableImportDialog } from './docker-variable-import'
import { KubernetesVariableImport } from './kubernetes-variable-import'

export function ScopedVariables({ scope, ownerId, title, initialRuntime = 'docker' }) {
  const [runtime, setRuntime] = useState(initialRuntime)
  const [branchInput, setBranchInput] = useState('')
  const [branch, setBranch] = useState('')
  const kubernetes = runtime === 'kubernetes'
  const path = `/${kubernetes ? 'kubernetes-variable-scopes' : 'variable-scopes'}/${scope}/${encodeURIComponent(ownerId)}`
  return <Card className="space-y-4">
    <h2 className="text-xl font-semibold">{title}</h2>
    <fieldset className="min-w-0 rounded-[var(--radius-md)] border bg-surface-inset/40 px-4 pb-4">
      <legend className="px-1 text-sm font-semibold">Variable scope</legend>
      <div className="grid gap-3 md:grid-cols-[minmax(10rem,1fr)_minmax(0,2fr)] md:items-end">
        <SelectField label="Runtime" value={runtime} onChange={setRuntime} options={[{ value: 'docker', label: 'Docker / Compose' }, { value: 'kubernetes', label: 'Kubernetes' }]} />
        <form className="flex flex-wrap items-end gap-2" onSubmit={(event) => {
          event.preventDefault()
          setBranch(branchInput.trim().replace(/^refs\/heads\/(?=.)/, ''))
        }}>
          <div className="min-w-0 flex-1 basis-52"><Input label="Variable branch" value={branchInput} onChange={(event) => setBranchInput(event.target.value)} maxLength={256} placeholder="All branches (defaults)" /></div>
          <Button type="submit" variant="secondary" className="min-h-[var(--control-lg)]">Open variable scope</Button>
        </form>
      </div>
      <p className="mt-2 text-xs text-muted">Leave the branch blank for defaults, or enter an exact branch name for overrides.</p>
    </fieldset>
    <ScopeEditor key={`${runtime}:${branch}`} path={path} branch={branch} kubernetes={kubernetes} />
  </Card>
}

function ScopeEditor({ path, branch, kubernetes }) {
  const nameInput = useRef(null)
  const [name, setName] = useState('')
  const [value, setValue] = useState('')
  const [build, setBuild] = useState(false)
  const [kind, setKind] = useState('plain')
  const [secret, setSecret] = useState('')
  const [secretKey, setSecretKey] = useState('')
  const [removing, setRemoving] = useState(null)
  const [dockerImportOpen, setDockerImportOpen] = useState(false)
  const [dockerImportedCount, setDockerImportedCount] = useState(0)
  const client = useQueryClient()
  const suffix = branch ? `?branch=${encodeURIComponent(branch)}` : ''
  const key = ['scoped-variables', path, branch]
  const variables = useQuery({ queryKey: key, queryFn: () => api(path + suffix) })
  const binding = kind === 'secret' ? { kind, secret, key: secretKey } : { kind, value }
  async function refresh() {
    await Promise.all([
      client.invalidateQueries({ queryKey: key }),
      client.invalidateQueries({ queryKey: ['effective-variables'] }),
    ])
  }
  const save = useMutation({
    gcTime: 0,
    mutationFn: () => api(`${path}/${encodeURIComponent(name)}${suffix}`, { method: 'PUT', body: kubernetes ? binding : { value, use_at_build: build } }),
    onSuccess: async () => { setName(''); setValue(''); setBuild(false); setKind('plain'); setSecret(''); setSecretKey(''); await refresh() },
  })
  function edit(item) {
    save.reset()
    setName(item.runtime_name)
    setValue(item.binding?.value || '')
    setBuild(Boolean(item.use_at_build))
    setKind(item.binding?.kind || 'plain')
    setSecret(item.binding?.secret || '')
    setSecretKey(item.binding?.key || '')
    nameInput.current?.focus()
  }
  const remove = useMutation({
    mutationFn: (name) => api(`${path}/${encodeURIComponent(name)}${suffix}`, { method: 'DELETE' }),
    onSuccess: async () => { setRemoving(null); await refresh() },
  })
  const importValues = useMutation({
    gcTime: 0,
    mutationFn: (items) => api(path + suffix, { method: 'PUT', body: { items } }),
    onSuccess: refresh,
  })
  return <section className="space-y-3" aria-label="Selected variable scope">
    <h3 className="break-words text-sm font-medium">{branch ? `Branch ${branch}` : 'Defaults for all branches'}</h3>
    <div className="grid min-w-0 gap-4 xl:grid-cols-2 xl:items-start">
      <section aria-label="Saved variables" className="min-w-0 space-y-3 rounded-[var(--radius-md)] border bg-surface-inset/40 p-4">
        <h4 className="font-semibold">Saved variables</h4>
        {variables.isLoading ? <LoadingState label="Loading saved variables" /> : variables.error ? <ErrorState error={variables.error} retry={variables.refetch} /> : variables.data.items.length ? (
          <ul className="divide-y rounded border">{variables.data.items.map((item) => <li key={item.runtime_name} className="flex flex-wrap items-center justify-between gap-2 p-3">
            <span className="min-w-0 break-all font-mono text-sm">{item.runtime_name} <span className="font-sans text-xs text-muted">{item.binding ? (item.binding.kind === 'secret' ? 'Secret reference' : 'Plain value') : item.use_at_build ? 'BuildKit secret' : 'Runtime'}</span></span>
            <div className="flex gap-2">
              <Button size="sm" variant="secondary" disabled={save.isPending} onClick={() => edit(item)}>{item.binding ? 'Edit' : 'Replace'}<span className="sr-only"> {item.runtime_name}</span></Button>
              <Button size="sm" variant="ghost" onClick={() => { remove.reset(); setRemoving(item.runtime_name) }}>Remove<span className="sr-only"> {item.runtime_name}</span></Button>
            </div>
          </li>)}</ul>
        ) : <p className="text-sm text-muted">No values saved in this scope.</p>}
        {!kubernetes && <Button type="button" size="sm" variant="secondary"
          disabled={!variables.data || Boolean(variables.error) || save.isPending || remove.isPending}
          onClick={() => { setDockerImportedCount(0); setDockerImportOpen(true) }}>Import .env</Button>}
        {dockerImportOpen && <DockerVariableImportDialog
          destination={branch ? `branch ${branch}` : 'defaults for all branches'} path={path + suffix} existing={variables.data.items}
          onClose={() => setDockerImportOpen(false)} onSaved={async (count) => {
            await refresh()
            setDockerImportOpen(false)
            setDockerImportedCount(count)
          }} />}
        {dockerImportedCount > 0 && <p role="status" className="text-sm text-success">Imported {dockerImportedCount} {dockerImportedCount === 1 ? 'variable' : 'variables'}.</p>}
        {kubernetes && variables.data && <KubernetesVariableImport
          existing={new Set(variables.data.items.map((item) => item.runtime_name))}
          secretNames={new Set(variables.data.items.filter((item) => item.binding.kind === 'secret').map((item) => item.runtime_name))}
          pending={importValues.isPending} error={importValues.error} disabled={save.isPending || remove.isPending}
          onImport={(items, close) => importValues.mutate(items, { onSuccess: close })} />}
        {importValues.isSuccess && <p role="status" className="text-sm text-success">Imported {importValues.data.count} variables.</p>}
      </section>
      <form className="grid min-w-0 gap-3 rounded-[var(--radius-md)] border bg-surface-inset/40 p-4"
        onSubmit={(event) => { event.preventDefault(); if (!save.isPending) save.mutate() }}>
        <h4 className="font-semibold">Add or edit a variable</h4>
        <div className={kubernetes ? 'grid gap-3 sm:grid-cols-2' : undefined}>
          <Input ref={nameInput} label="Scoped variable name" value={name} onChange={(event) => setName(event.target.value)} pattern={kubernetes ? '[A-Z_][A-Z0-9_]{0,127}' : '[A-Za-z_][A-Za-z0-9_]{0,127}'} maxLength={128} required autoComplete="off" disabled={save.isPending} />
          {kubernetes && <SelectField label="Value type" value={kind} onChange={setKind} disabled={save.isPending} options={[{ value: 'plain', label: 'Plain value' }, { value: 'secret', label: 'Kubernetes Secret reference' }]} />}
        </div>
        {kubernetes ? <>
          {kind === 'secret' ? <div className="grid gap-3 sm:grid-cols-2">
            <Input label="Secret name" value={secret} onChange={(event) => setSecret(event.target.value)} maxLength={253} required disabled={save.isPending} hint="The Secret must exist in each target namespace." />
            <Input label="Secret key" value={secretKey} onChange={(event) => setSecretKey(event.target.value)} maxLength={253} required disabled={save.isPending} />
          </div> : <Textarea label="Scoped variable value" value={value} onChange={(event) => setValue(event.target.value)} maxLength={4096} disabled={save.isPending} hint="Plain values appear in generated YAML. Use Secret references for credentials." />}
        </> : <>
          {build ? <Textarea label="Scoped variable value" value={value} onChange={(event) => setValue(event.target.value)} autoComplete="off" disabled={save.isPending} />
          : <Input label="Scoped variable value" type="password" value={value} onChange={(event) => setValue(event.target.value)} autoComplete="new-password" disabled={save.isPending} />}
          <label className="flex min-h-10 items-center gap-2 text-sm"><input type="checkbox" className="size-5" checked={build} onChange={(event) => setBuild(event.target.checked)} disabled={save.isPending} />Use as a BuildKit secret</label>
        </>}
        {save.error && <ErrorState error={save.error} />}
        {save.isSuccess && <p role="status" className="text-sm text-success">Variable saved.</p>}
        <Button type="submit" className="w-fit" loading={save.isPending} disabled={!name || !variables.data}>Save scoped variable</Button>
      </form>
    </div>
    <Dialog open={Boolean(removing)} onClose={() => setRemoving(null)} destructive title="Remove scoped variable"
      description={`Remove ${removing} from this scope for future releases?`}
      actions={<><Button variant="secondary" onClick={() => setRemoving(null)}>Cancel</Button><Button variant="danger" loading={remove.isPending} onClick={() => remove.mutate(removing)}>Remove variable</Button></>}>
      {remove.error && <ErrorState error={remove.error} />}
    </Dialog>
  </section>
}
