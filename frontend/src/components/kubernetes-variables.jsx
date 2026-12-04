import { useEffect, useId, useRef, useState } from 'react'
import { Braces, Plus, Trash2 } from 'lucide-react'
import { Button, ErrorState, Input, Textarea } from './ui'
import { KubernetesVariableImport } from './kubernetes-variable-import'

const originLabels = { group_default: 'Project default', group_branch: 'Project branch', project_default: 'Source default', project_branch: 'Source branch' }

export function KubernetesVariables({ components, variables, inherited, editing, readOnly, disabled, mutation, onEdit, onCancel, onReview }) {
  const heading = useId()
  const editButtons = useRef(new Map())
  const previous = useRef(null)
  useEffect(() => {
    if (!editing && previous.current) editButtons.current.get(previous.current)?.focus()
    previous.current = editing
  }, [editing])
  return <section aria-labelledby={heading} className="min-w-0 rounded-[var(--radius-md)] border bg-surface p-4">
    <div className="flex items-start gap-3">
      <Braces className="mt-0.5 size-5 shrink-0 text-accent-strong" aria-hidden="true" />
      <div>
        <h3 id={heading} className="font-semibold">Environment variables</h3>
        <p className="mt-1 text-sm leading-5 text-muted">Use plain values for settings and Kubernetes Secret references for credentials.</p>
      </div>
    </div>
    <ul className="mt-4 divide-y rounded-[var(--radius-sm)] border bg-surface-raised">
      {components.map((component) => {
        const bindings = variables?.[component.name]
        const names = [...Object.keys(bindings?.environment || {}), ...(bindings?.secrets || []).map((secret) => secret.env)]
        const defaults = Object.entries(inherited?.[component.name] || {})
        return <li key={component.name} className="grid min-w-0 gap-3 p-3 sm:grid-cols-[minmax(0,1fr)_auto] sm:items-center">
          <div className="min-w-0">
            <p className="break-all font-mono text-sm font-semibold">{component.name}</p>
            <p className="mt-1 break-words text-xs text-muted">{names.length ? names.join(', ') : defaults.length ? 'No component overrides' : 'No variables configured'}</p>
            {defaults.length > 0 && <ul className="mt-2 flex flex-wrap gap-2" aria-label="Inherited variables">
              {defaults.map(([name, origin]) => <li key={name} className="max-w-full break-words rounded border bg-surface px-2 py-1 text-xs"><code>{name}</code> <span className="text-muted">{originLabels[origin]}</span></li>)}
            </ul>}
          </div>
          {!readOnly && editing !== component.name && <Button ref={(node) => {
            if (node) editButtons.current.set(component.name, node)
            else editButtons.current.delete(component.name)
          }} type="button" size="sm" variant="secondary" disabled={disabled || Boolean(editing)} onClick={() => onEdit(component.name)}>Edit variables<span className="sr-only"> for {component.name}</span></Button>}
          {editing === component.name && <VariableForm className="sm:col-span-2" bindings={bindings} inherited={inherited?.[component.name]} component={component.name} mutation={mutation} onCancel={onCancel} onReview={onReview} />}
        </li>
      })}
    </ul>
  </section>
}

function VariableForm({ className, bindings, inherited, component, mutation, onCancel, onReview }) {
  const [rows, setRows] = useState(() => [
    ...Object.entries(bindings?.environment || {}).map(([name, value]) => ({ name, value, kind: 'value' })),
    ...(bindings?.secrets || []).map(({ env, secret, key }) => ({ name: env, secret, key, kind: 'secret' })),
  ].map((row, id) => ({ ...row, id })))
  const nextId = useRef(rows.length)
  const heading = useId()
  const form = useRef(null)
  useEffect(() => { form.current?.focus() }, [])
  const submitting = mutation.isPending
  const seen = new Set()
  const duplicated = new Set()
  for (const { name } of rows) {
    if (!name) continue
    if (seen.has(name)) duplicated.add(name)
    seen.add(name)
  }

  function add(kind) {
    const id = nextId.current++
    setRows((current) => [...current, { id, kind, name: '', value: '', secret: '', key: '' }])
  }

  function update(id, field, value) {
    setRows((current) => current.map((row) => row.id === id ? { ...row, [field]: value } : row))
  }

  function importValues(items, close) {
    const values = new Map(items.map(({ name, value }) => [name, value]))
    const updated = rows.map((row) => {
      if (row.kind !== 'value' || !values.has(row.name)) return row
      const value = values.get(row.name)
      values.delete(row.name)
      return { ...row, value }
    })
    for (const [name, value] of values) {
      updated.push({ id: nextId.current++, kind: 'value', name, value })
    }
    setRows(updated)
    close()
  }

  function submit(event) {
    event.preventDefault()
    if (submitting || duplicated.size) return
    onReview({
      service: component,
      variables: {
        environment: Object.fromEntries(rows.filter((row) => row.kind === 'value').map((row) => [row.name, row.value])),
        secrets: rows.filter((row) => row.kind === 'secret').map((row) => ({ env: row.name, secret: row.secret, key: row.key })),
      },
    })
  }

  return <form ref={form} tabIndex={-1} className={className} aria-labelledby={heading} onSubmit={submit}>
    <fieldset disabled={submitting} className="grid min-w-0 gap-3 rounded-[var(--radius-sm)] border bg-surface-inset p-3 sm:p-4">
      <legend id={heading} className="px-1 text-sm font-semibold">Variables for {component}</legend>
      <p className="text-xs leading-5 text-muted">Plain values appear in the generated YAML. Secret references use a Secret name and key in the application’s namespace. Updating the plan keeps the cluster unchanged until you apply it.</p>
      {rows.map((row, index) => <fieldset key={row.id} className="grid min-w-0 gap-3 rounded-[var(--radius-sm)] border bg-surface p-3">
        <legend className="px-1 text-xs font-semibold">{row.kind === 'secret' ? 'Secret reference' : 'Plain value'} {index + 1}</legend>
        <Input label="Variable name" value={row.name} onChange={(event) => update(row.id, 'name', event.target.value)} required pattern="[A-Z_][A-Z0-9_]*" placeholder="LOG_LEVEL" autoComplete="off" error={duplicated.has(row.name) ? 'Each variable name must be unique.' : undefined} />
        {row.kind === 'secret' ? <div className="grid gap-3 sm:grid-cols-2">
          <Input label="Secret name" value={row.secret} onChange={(event) => update(row.id, 'secret', event.target.value)} required placeholder="app-runtime" autoComplete="off" />
          <Input label="Secret key" value={row.key} onChange={(event) => update(row.id, 'key', event.target.value)} required placeholder="api-token" autoComplete="off" />
        </div> : <Textarea label="Value" className="min-h-16" value={row.value} onChange={(event) => update(row.id, 'value', event.target.value)} placeholder="info" />}
        <Button type="button" size="sm" variant="ghost" className="w-fit" onClick={() => setRows((current) => current.filter((entry) => entry.id !== row.id))}><Trash2 className="size-4" aria-hidden="true" />Remove<span className="sr-only"> variable {row.name || index + 1}</span></Button>
      </fieldset>)}
      <div className="flex flex-wrap gap-2">
        <Button type="button" size="sm" variant="secondary" onClick={() => add('value')}><Plus className="size-4" aria-hidden="true" />Add plain value</Button>
        <Button type="button" size="sm" variant="secondary" onClick={() => add('secret')}><Plus className="size-4" aria-hidden="true" />Add Secret reference</Button>
      </div>
      <KubernetesVariableImport existing={seen} secretNames={new Set(rows.filter(({ kind }) => kind === 'secret').map(({ name }) => name))}
        inherited={inherited} disabled={submitting || duplicated.size > 0} onImport={importValues} />
      {mutation.error && <ErrorState error={mutation.error} />}
      <div className="flex flex-wrap justify-end gap-2 border-t pt-3">
        <Button type="button" variant="secondary" onClick={onCancel}>Cancel edits</Button>
        <Button type="submit" loading={submitting} disabled={duplicated.size > 0}>Update plan</Button>
      </div>
    </fieldset>
  </form>
}
