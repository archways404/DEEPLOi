import { forwardRef, useEffect, useId, useRef } from 'react'
import { AlertCircle, CheckCircle2, Circle, Clock3, LoaderCircle, X, XCircle } from 'lucide-react'
import { cn, titleCase } from '../lib/utils'

export const Button = forwardRef(function Button({ className, variant = 'primary', size = 'md', loading = false, children, disabled, ...props }, ref) {
  const variants = {
    primary: 'bg-accent text-canvas hover:bg-accent-strong active:translate-y-px disabled:bg-surface-muted disabled:text-subtle',
    secondary: 'border border-border-strong bg-transparent text-foreground hover:bg-surface-muted active:translate-y-px disabled:border-border disabled:text-subtle',
    ghost: 'bg-transparent text-muted hover:bg-surface-muted hover:text-foreground disabled:text-subtle',
    danger: 'bg-danger text-canvas hover:brightness-110 active:translate-y-px disabled:bg-danger-soft disabled:text-subtle',
  }
  const sizes = { sm: 'min-h-8 px-3 text-xs', md: 'min-h-10 px-4 text-sm', lg: 'min-h-12 px-5 text-sm' }
  return <button ref={ref} className={cn('inline-flex items-center justify-center gap-2 rounded-[var(--radius-sm)] font-semibold transition motion-reduce:transition-none focus-visible:outline-2 disabled:translate-y-0', variants[variant], sizes[size], className)} disabled={disabled || loading} aria-busy={loading || undefined} {...props}>
    {loading && <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />}{children}
  </button>
})

export const Input = forwardRef(function Input({ label, error, hint, className, id, ...props }, ref) {
  const generated = useId()
  const inputId = id || generated
  const description = error ? `${inputId}-error` : hint ? `${inputId}-hint` : undefined
  return <label className="grid gap-1.5 text-sm font-medium text-foreground" htmlFor={inputId}>
    {label}
    <input ref={ref} id={inputId} className={cn('min-h-11 w-full rounded-[var(--radius-sm)] border bg-surface-raised px-3 text-foreground placeholder:text-subtle hover:border-border-strong focus-visible:border-accent disabled:bg-surface-muted disabled:text-subtle', error && 'border-danger', className)} aria-invalid={Boolean(error)} aria-describedby={description} {...props} />
    {error && <span id={`${inputId}-error`} className="flex items-center gap-1 text-xs text-danger"><AlertCircle className="size-3.5" aria-hidden="true" />{error}</span>}
    {!error && hint && <span id={`${inputId}-hint`} className="text-xs font-normal text-muted">{hint}</span>}
  </label>
})

export function Textarea({ label, error, hint, className, id, ...props }) {
  const generated = useId()
  const inputId = id || generated
  return <label className="grid gap-1.5 text-sm font-medium text-foreground" htmlFor={inputId}>{label}<textarea id={inputId} className={cn('min-h-28 w-full resize-y rounded-[var(--radius-sm)] border bg-surface-raised p-3 font-mono text-sm text-foreground placeholder:text-subtle hover:border-border-strong focus-visible:border-accent', error && 'border-danger', className)} aria-invalid={Boolean(error)} {...props} />{error ? <span className="text-xs text-danger">{error}</span> : hint && <span className="text-xs font-normal text-muted">{hint}</span>}</label>
}

const statusMap = {
  active: ['success', CheckCircle2], ready: ['success', CheckCircle2], connected: ['success', CheckCircle2], succeeded: ['success', CheckCircle2],
  failed: ['danger', XCircle], error: ['danger', XCircle], canceled: ['danger', XCircle],
  queued: ['muted', Clock3], pending: ['muted', Clock3], not_configured: ['muted', Circle], not_tested: ['muted', Circle],
  running: ['info', LoaderCircle], fetching: ['info', LoaderCircle], validating: ['info', LoaderCircle], building: ['info', LoaderCircle], built: ['info', LoaderCircle], staging: ['info', LoaderCircle], verifying: ['info', LoaderCircle], promoting: ['info', LoaderCircle], retrying: ['warning', LoaderCircle],
  manual_action_required: ['warning', AlertCircle], drifted: ['warning', AlertCircle], retired: ['muted', Circle], superseded: ['muted', Circle], rolled_back: ['warning', AlertCircle],
}

export function Status({ value, className }) {
  const [tone, Icon] = statusMap[value] || ['muted', Circle]
  const tones = { success: 'bg-accent-soft text-success', danger: 'bg-danger-soft text-danger', warning: 'bg-warning-soft text-warning', info: 'bg-info-soft text-info', muted: 'bg-surface-muted text-muted' }
  return <span className={cn('inline-flex min-h-6 items-center gap-1.5 rounded-full px-2.5 text-xs font-semibold', tones[tone], className)}><Icon className={cn('size-3.5', ['running','fetching','validating','building','staging','verifying','promoting','retrying'].includes(value) && 'animate-spin motion-reduce:animate-none')} aria-hidden="true" />{titleCase(value)}</span>
}

export function Card({ className, children, ...props }) {
  return <section className={cn('rounded-[var(--radius-lg)] border bg-surface p-5', className)} {...props}>{children}</section>
}

export function EmptyState({ icon: Icon = Circle, title, description, action }) {
  return <div className="grid min-h-64 place-items-center rounded-[var(--radius-lg)] border border-dashed bg-surface p-8 text-center"><div className="max-w-md"><span className="mx-auto mb-4 grid size-11 place-items-center rounded-full bg-surface-muted text-muted"><Icon className="size-5" aria-hidden="true" /></span><h2 className="text-lg font-semibold">{title}</h2><p className="mt-2 text-sm leading-6 text-muted">{description}</p>{action && <div className="mt-5">{action}</div>}</div></div>
}

export function LoadingState({ label = 'Loading' }) {
  return <div className="grid min-h-56 place-items-center text-sm text-muted" role="status"><span className="flex items-center gap-2"><LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />{label}</span></div>
}

export function ErrorState({ error, retry }) {
  return <div className="rounded-[var(--radius-md)] border bg-danger-soft p-4 text-sm text-danger" role="alert"><div className="flex gap-3"><AlertCircle className="mt-0.5 size-4 shrink-0" aria-hidden="true" /><div><p className="font-semibold">The request could not be completed</p><p className="mt-1">{error?.message || 'An unexpected error occurred.'}</p>{retry && <Button variant="secondary" size="sm" className="mt-3" onClick={retry}>Try again</Button>}</div></div></div>
}

export function Dialog({ open, onClose, title, description, children, actions, destructive = false }) {
  const panelRef = useRef(null)
  const titleId = useId()
  const previousFocus = useRef(null)
  useEffect(() => {
    if (!open) return
    previousFocus.current = document.activeElement
    panelRef.current?.focus()
    const onKey = (event) => { if (event.key === 'Escape') onClose() }
    document.addEventListener('keydown', onKey)
    return () => { document.removeEventListener('keydown', onKey); previousFocus.current?.focus?.() }
  }, [open, onClose])
  if (!open) return null
  return <div className="fixed inset-0 z-50 grid place-items-center bg-[var(--overlay)] p-4" onMouseDown={(event) => { if (event.currentTarget === event.target) onClose() }}><div ref={panelRef} role="dialog" aria-modal="true" aria-labelledby={titleId} tabIndex={-1} className="w-full max-w-lg rounded-[var(--radius-lg)] border bg-surface-raised p-6 shadow-[var(--shadow)]"><div className="flex items-start justify-between gap-4"><div><h2 id={titleId} className="text-xl font-semibold">{title}</h2>{description && <p className={cn('mt-2 text-sm leading-6', destructive ? 'text-danger' : 'text-muted')}>{description}</p>}</div><Button variant="ghost" size="sm" aria-label="Close dialog" onClick={onClose}><X className="size-4" /></Button></div><div className="mt-5">{children}</div>{actions && <div className="mt-6 flex flex-wrap justify-end gap-2">{actions}</div>}</div></div>
}
