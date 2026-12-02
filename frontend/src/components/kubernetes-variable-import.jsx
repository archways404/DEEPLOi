import { useEffect, useId, useRef, useState } from 'react'
import { Button, ErrorState, Textarea } from './ui'
import { parseEnvironmentImport } from '../lib/environment-import'

export function KubernetesVariableImport({ existing, secretNames, inherited, pending = false, error, disabled, onImport }) {
  const [open, setOpen] = useState(false)
  const id = useId()
  const trigger = useRef(null)
  const restoreFocus = useRef(false)
  useEffect(() => {
    if (!open && !pending && !disabled && restoreFocus.current) {
      trigger.current?.focus()
      restoreFocus.current = false
    }
  }, [open, pending, disabled])
  function close() {
    restoreFocus.current = true
    setOpen(false)
  }
  return <div className="space-y-3">
    <Button ref={trigger} type="button" size="sm" variant="secondary" aria-expanded={open} aria-controls={open ? id : undefined} disabled={disabled || pending} onClick={() => setOpen(!open)}>Import .env</Button>
    {open && <ImportPreview id={id} existing={existing} secretNames={secretNames} inherited={inherited}
      pending={pending} disabled={disabled} error={error} onImport={(items) => onImport(items, close)} />}
  </div>
}

function ImportPreview({ id, existing, secretNames, inherited = {}, pending, disabled, error, onImport }) {
  const [text, setText] = useState('')
  let items = []
  let invalid
  try {
    items = parseEnvironmentImport(text)
    const encoder = new TextEncoder()
    for (const { name, value } of items) {
      if (!/^[A-Z_][A-Z0-9_]*$/.test(name)) throw new Error(`${name} must use uppercase letters, digits, or underscores.`)
      if (encoder.encode(value).length > 4096 || value.includes('\0')) throw new Error(`${name} must be at most 4 KiB and contain no NUL bytes.`)
      if (secretNames.has(name)) throw new Error(`${name} is already a Kubernetes Secret reference. Remove it from the pasted text to continue.`)
    }
  } catch (error) {
    invalid = error.message
  }
  const replacements = items.filter(({ name }) => existing.has(name)).length
  const overrides = items.filter(({ name }) => !existing.has(name) && Object.hasOwn(inherited, name)).length
  return <div id={id} className="space-y-3 rounded-[var(--radius-sm)] border bg-surface-raised p-3">
    <Textarea label=".env contents" value={text} onChange={(event) => setText(event.target.value)} maxLength={131072}
      autoComplete="off" spellCheck={false} disabled={disabled || pending} error={invalid}
      hint="Paste up to 64 NAME=value assignments. Plain values appear in generated YAML. Use Kubernetes Secret references for credentials." />
    {!invalid && items.length > 0 && <>
      <p role="status" className="text-xs text-muted">{items.length - replacements - overrides} new, {replacements} to replace{overrides > 0 ? `, ${overrides} inherited to override` : ''}</p>
      <ul aria-label="Variable names to import" className="flex max-h-32 flex-wrap gap-2 overflow-auto text-xs">
        {items.map(({ name }) => <li key={name} className="break-all rounded border px-2 py-1 font-mono">{name}</li>)}
      </ul>
    </>}
    {error && <ErrorState error={error} />}
    <Button type="button" size="sm" disabled={disabled || Boolean(invalid) || !items.length} loading={pending} onClick={() => onImport(items)}>Import variables</Button>
  </div>
}
