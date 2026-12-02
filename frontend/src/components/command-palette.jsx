import { useEffect, useMemo, useRef, useState } from 'react'
import { Activity, AlertTriangle, Blocks, Boxes, CloudCog, FolderGit2, GitFork, Layers3, Plus, Radar, Route, Search, Server, Settings } from 'lucide-react'
import { useNavigate } from 'react-router'
import { Dialog } from './ui'
import { cn } from '../lib/utils'

const commands = [
  { label: 'Overview', description: 'Control-plane health and recent changes', href: '/dashboard', group: 'Navigate', icon: Radar },
  { label: 'Projects', description: 'Repositories, environments, and variables', href: '/projects', group: 'Navigate', icon: FolderGit2 },
  { label: 'Create project', description: 'Group repositories and their environments', href: '/projects?create=true', group: 'Create', icon: Plus },
  { label: 'Applications', description: 'Docker and Kubernetes applications together', href: '/applications', group: 'Navigate', icon: Layers3 },
  { label: 'Deploy application', description: 'Choose Git, Compose, or an immutable OCI image', href: '/applications?deploy=true', group: 'Create', icon: Plus, keywords: 'new import image repository' },
  { label: 'Issues', description: 'Prioritized failures and recommended recovery actions', href: '/issues', group: 'Operate', icon: AlertTriangle },
  { label: 'Deployments', description: 'Runtime instances and service health', href: '/deployments', group: 'Operate', icon: Boxes },
  { label: 'Destinations', description: 'Local Docker and connected cluster placement', href: '/destinations', group: 'Infrastructure', icon: Server },
  { label: 'Kubernetes', description: 'Cluster health and managed applications', href: '/clusters', group: 'Infrastructure', icon: CloudCog },
  { label: 'Topology', description: 'Visual request and resource relationships', href: '/topology', group: 'Observe', icon: GitFork },
  { label: 'Observability', description: 'Live traffic, metrics, and runtime output', href: '/observability', group: 'Observe', icon: Activity },
  { label: 'Routes', description: 'Domains, TLS, and access protection', href: '/routes', group: 'Infrastructure', icon: Route },
  { label: 'Integrations', description: 'Connected providers and operational dependencies', href: '/integrations', group: 'Configure', icon: Blocks },
  { label: 'Activity', description: 'Immutable operator and system event ledger', href: '/activity', group: 'Observe', icon: Activity },
  { label: 'Readiness and recovery', description: 'Diagnostics, backups, and control-plane settings', href: '/settings', group: 'Configure', icon: Settings, keywords: 'settings backup restore diagnostics' },
]

export function CommandPalette({ open, onClose, publicDemo }) {
  if (!open) return null
  return <CommandPaletteDialog onClose={onClose} publicDemo={publicDemo} />
}

function CommandPaletteDialog({ onClose, publicDemo }) {
  const [query, setQuery] = useState('')
  const [activeIndex, setActiveIndex] = useState(0)
  const inputRef = useRef(null)
  const navigate = useNavigate()
  const results = useMemo(() => {
    const needle = query.trim().toLowerCase()
    const available = publicDemo ? commands.filter(({ group }) => !['Create', 'Configure'].includes(group)) : commands
    if (!needle) return available
    return available.filter((command) => `${command.label} ${command.description} ${command.group} ${command.keywords || ''}`.toLowerCase().includes(needle))
  }, [publicDemo, query])

  useEffect(() => {
    const frame = requestAnimationFrame(() => inputRef.current?.focus())
    return () => cancelAnimationFrame(frame)
  }, [])

  function run(command) {
    if (!command) return
    onClose()
    navigate(command.href)
  }

  function onKeyDown(event) {
    if (event.key === 'ArrowDown') {
      event.preventDefault()
      setActiveIndex((index) => results.length ? (index + 1) % results.length : 0)
    }
    if (event.key === 'ArrowUp') {
      event.preventDefault()
      setActiveIndex((index) => results.length ? (index - 1 + results.length) % results.length : 0)
    }
    if (event.key === 'Enter') {
      event.preventDefault()
      run(results[activeIndex])
    }
  }

  return <Dialog open onClose={onClose} title="Command center" description={publicDemo ? 'Open a sample workspace.' : 'Move directly to a workspace or start a deployment.'} size="lg" bodyClassName="mt-4">
    <div className="relative">
      <Search className="pointer-events-none absolute left-3 top-1/2 size-4 -translate-y-1/2 text-muted" aria-hidden="true" />
      <input
        ref={inputRef}
        value={query}
        onChange={(event) => { setQuery(event.target.value); setActiveIndex(0) }}
        onKeyDown={onKeyDown}
        className="min-h-12 w-full rounded-[var(--radius-md)] border border-border-strong bg-surface-inset py-2 pl-10 pr-20 text-sm text-foreground outline-none transition-colors placeholder:text-muted focus:border-accent focus:ring-2 focus:ring-accent/25"
        placeholder="Search workspaces and actions"
        aria-label="Search commands"
        aria-controls="command-results"
      />
      <kbd className="pointer-events-none absolute right-3 top-1/2 -translate-y-1/2 rounded border bg-surface px-1.5 py-0.5 font-mono text-[0.625rem] text-muted">ESC</kbd>
    </div>
    <div id="command-results" className="scroll-cue mt-3 max-h-[min(28rem,60vh)] overflow-y-auto" aria-live="polite">
      {results.length ? <div className="grid gap-1">{results.map((command, index) => {
        const Icon = command.icon
        return <button
          key={command.href}
          type="button"
          onClick={() => run(command)}
          onMouseEnter={() => setActiveIndex(index)}
          className={cn('grid min-h-16 w-full grid-cols-[2.5rem_minmax(0,1fr)_auto] items-center gap-3 rounded-[var(--radius-sm)] px-3 py-2 text-left transition-colors motion-reduce:transition-none', index === activeIndex ? 'bg-accent-soft text-foreground' : 'text-muted hover:bg-surface-muted hover:text-foreground')}
        >
          <span className={cn('grid size-10 place-items-center rounded-[var(--radius-sm)] border', index === activeIndex ? 'border-accent/40 bg-accent-soft text-accent-strong' : 'bg-surface text-muted')}><Icon className="size-4.5" aria-hidden="true" /></span>
          <span className="min-w-0"><span className="block truncate text-sm font-semibold text-foreground">{command.label}</span><span className="mt-0.5 block truncate text-xs">{command.description}</span></span>
          <span className="hidden rounded-full border bg-surface px-2 py-1 font-mono text-[0.625rem] uppercase tracking-[0.08em] text-muted sm:inline-flex">{command.group}</span>
        </button>
      })}</div> : <div className="grid min-h-40 place-items-center rounded-[var(--radius-md)] border border-dashed bg-surface-inset p-6 text-center"><div><Search className="mx-auto size-5 text-muted" aria-hidden="true" /><p className="mt-3 text-sm font-semibold">No matching command</p><p className="mt-1 text-xs text-muted">Try a workspace, runtime, or action name.</p></div></div>}
    </div>
    <div className="mt-3 flex flex-wrap items-center gap-x-4 gap-y-2 border-t pt-3 font-mono text-[0.625rem] uppercase tracking-[0.08em] text-muted"><span><kbd className="mr-1 rounded border bg-surface px-1.5 py-0.5">↑↓</kbd>Move</span><span><kbd className="mr-1 rounded border bg-surface px-1.5 py-0.5">Enter</kbd>Open</span><span className="ml-auto">{results.length} commands</span></div>
  </Dialog>
}
