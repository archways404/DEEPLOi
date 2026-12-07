import { forwardRef, useEffect, useId, useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { AlertCircle, Check, CheckCircle2, ChevronDown, Circle, Clock3, LoaderCircle, XCircle } from 'lucide-react'
import { cn, titleCase } from '../lib/utils'

export const Button = forwardRef(function Button({ className, variant = 'primary', size = 'md', loading = false, children, disabled, ...props }, ref) {
  const variants = {
    primary: 'border border-accent bg-accent text-accent-ink hover:bg-accent-strong hover:border-accent-strong active:translate-y-px disabled:border-border disabled:bg-surface-muted disabled:text-muted',
    secondary: 'border border-border-strong bg-surface-raised text-foreground hover:bg-surface-muted hover:border-foreground/40 active:translate-y-px disabled:border-border disabled:bg-surface disabled:text-muted',
    ghost: 'border border-transparent bg-transparent text-muted hover:bg-surface-muted hover:text-foreground active:bg-surface-inset disabled:text-muted',
    danger: 'border border-danger bg-danger text-accent-ink hover:brightness-110 active:translate-y-px disabled:border-border disabled:bg-danger-soft disabled:text-muted',
  }
  const sizes = { sm: 'min-h-[var(--control-sm)] px-3 text-xs', md: 'min-h-[var(--control-md)] px-4 text-sm', lg: 'min-h-[var(--control-lg)] px-5 text-sm' }
  return <button ref={ref} className={cn('inline-flex items-center justify-center gap-2 rounded-[var(--radius-sm)] font-semibold transition-[background-color,border-color,color,transform] duration-[var(--duration-fast)] ease-[var(--ease-standard)] motion-reduce:transition-none disabled:translate-y-0', variants[variant], sizes[size], className)} disabled={disabled || loading} aria-busy={loading || undefined} {...props}>
    {loading && <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />}{children}
  </button>
})

export const Input = forwardRef(function Input({ label, hideLabel = false, error, hint, className, id, ...props }, ref) {
  const generated = useId()
  const inputId = id || generated
  const description = error ? `${inputId}-error` : hint ? `${inputId}-hint` : undefined
  return <label className="grid min-w-0 content-start gap-2 text-sm font-medium text-foreground" htmlFor={inputId}>
    {label && <span className={hideLabel ? 'sr-only' : undefined}>{label}</span>}
    <input ref={ref} id={inputId} className={cn('h-[var(--control-lg)] min-w-0 w-full rounded-[var(--radius-sm)] border bg-surface-raised px-3 text-foreground transition-colors duration-[var(--duration-fast)] placeholder:text-subtle hover:border-border-strong focus-visible:border-accent disabled:bg-surface-muted disabled:text-subtle', error && 'border-danger', className)} aria-invalid={Boolean(error)} aria-describedby={description} {...props} />
    {error && <span id={`${inputId}-error`} className="flex items-center gap-1.5 text-xs font-normal text-danger"><AlertCircle className="size-3.5" aria-hidden="true" />{error}</span>}
    {!error && hint && <span id={`${inputId}-hint`} className="text-xs font-normal leading-5 text-muted">{hint}</span>}
  </label>
})

export function Textarea({ label, error, hint, className, id, ...props }) {
  const generated = useId()
  const inputId = id || generated
  const description = error ? `${inputId}-error` : hint ? `${inputId}-hint` : undefined
  return <label className="grid min-w-0 content-start gap-2 text-sm font-medium text-foreground" htmlFor={inputId}>{label}<textarea id={inputId} className={cn('min-h-28 min-w-0 w-full resize-y rounded-[var(--radius-sm)] border bg-surface-raised p-3 font-mono text-sm text-foreground transition-colors duration-[var(--duration-fast)] placeholder:text-subtle hover:border-border-strong focus-visible:border-accent', error && 'border-danger', className)} aria-invalid={Boolean(error)} aria-describedby={description} {...props} />{error ? <span id={`${inputId}-error`} className="text-xs font-normal text-danger">{error}</span> : hint && <span id={`${inputId}-hint`} className="text-xs font-normal leading-5 text-muted">{hint}</span>}</label>
}

export function SelectField({ label, value, onChange, options, placeholder = 'Choose an option', hint, disabled = false }) {
  const [open, setOpen] = useState(false)
  const [active, setActive] = useState(0)
  const rootRef = useRef(null)
  const id = useId()
  const selected = options.find((option) => option.value === value)
  const unavailable = disabled || options.length === 0
  useEffect(() => {
    const close = (event) => { if (!rootRef.current?.contains(event.target)) setOpen(false) }
    document.addEventListener('pointerdown', close)
    return () => document.removeEventListener('pointerdown', close)
  }, [])
  function choose(option) { onChange(option.value); setOpen(false) }
  function onKeyDown(event) {
    if (unavailable) return
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault()
      setOpen(true)
      setActive((current) => (current + (event.key === 'ArrowDown' ? 1 : -1) + options.length) % options.length)
    }
    if ((event.key === 'Enter' || event.key === ' ') && open) { event.preventDefault(); choose(options[active]) }
  }
  return <div ref={rootRef} className="relative grid min-w-0 content-start gap-2 text-sm font-medium" onKeyDown={(event) => {
    if (event.key !== 'Escape' || !open) return
    event.preventDefault()
    setOpen(false)
    rootRef.current?.querySelector('button')?.focus()
  }}>
    <span id={`${id}-label`}>{label}</span>
    <button type="button" disabled={unavailable} aria-labelledby={`${id}-label ${id}-value`} aria-haspopup="listbox" aria-expanded={open && !unavailable} aria-controls={`${id}-listbox`} onClick={() => setOpen((current) => !current)} onKeyDown={onKeyDown} className="flex h-[var(--control-lg)] w-full min-w-0 items-center justify-between gap-3 rounded-[var(--radius-sm)] border bg-surface-raised px-3 text-left transition-colors duration-[var(--duration-fast)] hover:border-border-strong disabled:bg-surface-muted disabled:text-subtle">
      <span id={`${id}-value`} className={cn('truncate', !selected && 'text-subtle')}>{selected?.label || placeholder}</span><ChevronDown className={cn('size-4 shrink-0 text-muted transition-transform duration-[var(--duration-fast)]', open && 'rotate-180')} aria-hidden="true" />
    </button>
    {hint && <span className="text-xs font-normal leading-5 text-muted">{hint}</span>}
    {open && !unavailable && <ul id={`${id}-listbox`} role="listbox" aria-labelledby={`${id}-label`} className="absolute inset-x-0 top-[calc(100%+0.35rem)] z-50 max-h-64 overflow-y-auto rounded-[var(--radius-md)] border bg-surface-raised p-1.5 shadow-[var(--shadow-float)] scroll-cue">
      {options.map((option, index) => <li key={option.value} role="option" aria-selected={option.value === value}><button type="button" onMouseEnter={() => setActive(index)} onClick={() => choose(option)} className={cn('flex min-h-10 w-full items-center justify-between gap-3 rounded-[var(--radius-sm)] px-3 text-left text-sm font-medium hover:bg-surface-muted', active === index && 'bg-surface-muted', option.value === value && 'text-accent-strong')}><span className="min-w-0"><span className="block truncate">{option.label}</span>{option.detail && <span className="mt-0.5 block truncate text-xs font-normal text-muted">{option.detail}</span>}</span>{option.value === value && <Check className="size-4 shrink-0" aria-hidden="true" />}</button></li>)}
    </ul>}
  </div>
}

const statusMap = {
  active: ['success', CheckCircle2], ready: ['success', CheckCircle2], connected: ['success', CheckCircle2], configured: ['success', CheckCircle2], succeeded: ['success', CheckCircle2], healthy: ['success', CheckCircle2],
  failed: ['danger', XCircle], error: ['danger', XCircle], critical: ['danger', XCircle], unhealthy: ['danger', XCircle], canceled: ['danger', XCircle],
  queued: ['muted', Clock3], pending: ['muted', Clock3], not_configured: ['muted', Circle], not_tested: ['muted', Circle],
  running: ['info', LoaderCircle], fetching: ['info', LoaderCircle], validating: ['info', LoaderCircle], building: ['info', LoaderCircle], built: ['info', LoaderCircle], staging: ['info', LoaderCircle], verifying: ['info', LoaderCircle], promoting: ['info', LoaderCircle], retrying: ['warning', LoaderCircle],
  warning: ['warning', AlertCircle], approval_blocked: ['warning', AlertCircle], manual_action_required: ['warning', AlertCircle], drifted: ['warning', AlertCircle], retired: ['muted', Circle], superseded: ['muted', Circle], rolled_back: ['warning', AlertCircle],
}

export function Status({ value, className }) {
  const [tone, Icon] = statusMap[value] || ['muted', Circle]
  const tones = { success: 'bg-success-soft text-success', danger: 'bg-danger-soft text-danger', warning: 'bg-warning-soft text-warning', info: 'bg-info-soft text-info', muted: 'bg-surface-muted text-muted' }
  const spinning = ['running','fetching','validating','building','staging','verifying','promoting','retrying'].includes(value)
  return <span className={cn('inline-flex min-h-6 shrink-0 items-center gap-1.5 rounded-full px-2.5 font-mono text-[0.6875rem] font-semibold uppercase tracking-[0.06em]', tones[tone], className)}><Icon className={cn('size-3.5', spinning && 'animate-spin motion-reduce:animate-none')} aria-hidden="true" />{titleCase(value)}</span>
}

export function Card({ className, children, tone = 'default', ...props }) {
  const tones = { default: 'bg-surface', raised: 'bg-surface-raised shadow-[var(--shadow-panel)]', inset: 'bg-surface-inset', accent: 'border-accent/40 bg-accent-soft' }
  return <section className={cn('min-w-0 rounded-[var(--radius-lg)] border p-5', tones[tone], className)} {...props}>{children}</section>
}

export function EmptyState({ icon: Icon = Circle, title, description, action }) {
  return <div className="grid min-h-64 place-items-center rounded-[var(--radius-lg)] border border-dashed bg-surface p-8 text-center"><div className="max-w-md"><span className="mx-auto mb-4 grid size-11 place-items-center rounded-[var(--radius-md)] bg-surface-muted text-muted"><Icon className="size-5" aria-hidden="true" /></span><h2 className="text-lg font-semibold">{title}</h2><p className="mt-2 text-sm leading-6 text-muted">{description}</p>{action && <div className="mt-5">{action}</div>}</div></div>
}

export function LoadingState({ label = 'Loading' }) {
  return <div className="grid min-h-56 place-items-center text-sm text-muted" role="status"><span className="flex items-center gap-2"><LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />{label}</span></div>
}

export function ErrorState({ error, retry }) {
  return <div className="rounded-[var(--radius-md)] border border-danger/40 bg-danger-soft p-4 text-sm text-danger" role="alert"><div className="flex gap-3"><AlertCircle className="mt-0.5 size-4 shrink-0" aria-hidden="true" /><div><p className="font-semibold">The request could not be completed</p><p className="mt-1 leading-5">{error?.message || 'An unexpected error occurred.'}</p>{retry && <Button variant="secondary" size="sm" className="mt-3" onClick={retry}>Try again</Button>}</div></div></div>
}

export function Dialog({ open, onClose, title, description, children, actions, destructive = false, size = 'md', bodyClassName }) {
  const panelRef = useRef(null)
  const backdropPressed = useRef(false)
  const titleId = useId()
  const descriptionId = useId()
  useLayoutEffect(() => {
    if (!open) return
    const panel = panelRef.current
    const previousFocus = document.activeElement
    panel.showModal()
    return () => {
      panel.close()
      // React may remove the dialog before the browser restores the trigger.
      queueMicrotask(() => {
        if (!(previousFocus instanceof HTMLElement) || !previousFocus.isConnected) return
        if (document.activeElement === document.body || panel.contains(document.activeElement)) {
          previousFocus.focus({ preventScroll: true })
        }
      })
    }
  }, [open])
  if (!open) return null
  const sizes = { sm: 'max-w-md', md: 'max-w-lg', lg: 'max-w-3xl', xl: 'max-w-6xl' }
  return createPortal(<dialog
    ref={panelRef} aria-labelledby={titleId} aria-describedby={description ? descriptionId : undefined}
    className={cn('workspace-dialog fixed inset-0 m-auto h-fit max-h-[calc(100dvh-1.5rem)] w-[calc(100%-1.5rem)] flex-col overflow-hidden rounded-[var(--radius-lg)] border bg-surface-raised text-foreground shadow-[var(--shadow-float)] backdrop:bg-[var(--overlay)] open:flex sm:max-h-[calc(100dvh-3rem)] sm:w-[calc(100%-3rem)]', sizes[size] || sizes.md)}
    onCancel={(event) => {
      if (event.target !== event.currentTarget) return
      event.preventDefault()
      onClose()
    }}
    onPointerDown={(event) => { backdropPressed.current = isDialogBackdrop(event) }}
    onPointerCancel={() => { backdropPressed.current = false }}
    onClick={(event) => {
      const dismiss = backdropPressed.current && isDialogBackdrop(event)
      backdropPressed.current = false
      if (dismiss) onClose()
    }}
  >
    <header className="min-w-0 shrink-0 border-b px-4 py-3 sm:px-6 sm:py-4">
      <h2 id={titleId} className="wrap-anywhere text-lg font-semibold tracking-tight sm:text-xl">{title}</h2>
      {description && <p id={descriptionId} className={cn('mt-1 wrap-anywhere text-sm leading-5', destructive ? 'text-danger' : 'text-muted')}>{description}</p>}
    </header>
    <div className="scroll-cue min-h-0 min-w-0 overflow-y-auto overscroll-contain">
      <div className={cn('min-w-0 wrap-anywhere p-4 sm:p-6', bodyClassName)}>{children}</div>
    </div>
    {actions && <footer className="flex shrink-0 flex-wrap justify-end gap-2 border-t px-4 py-3 sm:px-6">{actions}</footer>}
  </dialog>, document.body)
}


function isDialogBackdrop(event) {
  if (event.target !== event.currentTarget) return false
  const { top, right, bottom, left } = event.currentTarget.getBoundingClientRect()
  return event.clientX < left || event.clientX >= right || event.clientY < top || event.clientY >= bottom
}
