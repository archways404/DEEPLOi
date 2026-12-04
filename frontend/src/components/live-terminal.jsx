import { useContext, useEffect, useMemo, useRef, useState } from 'react'
import { ArrowDownToLine, Check, Copy, Download, FileText, PanelBottom, Pause, Play, RefreshCw, Search, TerminalSquare, Wifi, WifiOff } from 'lucide-react'
import { Button, Input } from './ui'
import { cn } from '../lib/utils'
import { TerminalPanelContext } from '../lib/terminal-panel'

const ANSI_ESCAPE = new RegExp(`${String.fromCharCode(27)}\\[[0-?]*[ -/]*[@-~]`, 'g')
const STREAM_REFRESH_SECONDS = 2

export function LiveTerminal({ initialEntries = [], streamUrl, title = 'runtime.console', compact = false, polling = false, releaseOutput, docked = false, onDock, redactionNote = 'Secrets redacted before delivery' }) {
  const openTerminal = useContext(TerminalPanelContext)
  const [snapshot, setSnapshot] = useState(null)
  const [paused, setPaused] = useState(false)
  const [follow, setFollow] = useState(true)
  const [connection, setConnection] = useState(streamUrl ? 'connecting' : polling ? 'polling' : 'snapshot')
  const [source, setSource] = useState('all')
  const [filter, setFilter] = useState('')
  const [copied, setCopied] = useState(false)
  const [frozenEntries, setFrozenEntries] = useState(null)
  const viewportRef = useRef(null)

  useEffect(() => {
    if (!streamUrl || paused) return undefined
    const stream = new EventSource(streamUrl)
    stream.onopen = () => setConnection('live')
    stream.onmessage = (event) => {
      try {
        const next = JSON.parse(event.data)
        if (next.error) {
          setConnection('reconnecting')
          return
        }
        setSnapshot(next)
        setConnection('live')
      } catch {
        setConnection('reconnecting')
      }
    }
    stream.onerror = () => setConnection('reconnecting')
    return () => stream.close()
  }, [paused, streamUrl])

  const latestEntries = snapshot?.items || initialEntries
  const entries = paused && frozenEntries ? frozenEntries : latestEntries
  const sources = useMemo(() => [...new Set(entries.map((entry) => entry.source))], [entries])
  const activeSource = source === 'all' || sources.includes(source) ? source : 'all'
  const search = useMemo(() => literalSearch(filter), [filter])
  const lines = useMemo(() => buildLines(entries, activeSource, search), [entries, activeSource, search])

  useEffect(() => {
    if (follow && viewportRef.current) viewportRef.current.scrollTop = viewportRef.current.scrollHeight
  }, [follow, lines])

  function stopFollowingWhenScrolledUp(event) {
    const { scrollHeight, scrollTop, clientHeight } = event.currentTarget
    if (scrollHeight - scrollTop - clientHeight > 8) setFollow(false)
  }

  async function copyOutput() {
    await navigator.clipboard.writeText(lines.map((line) => line.text).join('\n'))
    setCopied(true)
    window.setTimeout(() => setCopied(false), 1400)
  }

  function togglePaused() {
    if (paused) setFrozenEntries(null)
    else setFrozenEntries(latestEntries)
    setPaused((value) => !value)
  }

  function downloadOutput() {
    const blob = new Blob([lines.map((line) => line.text).join('\n')], { type: 'text/plain' })
    const url = URL.createObjectURL(blob)
    const link = document.createElement('a')
    link.href = url
    link.download = `${title.replace(/[^a-z0-9.-]+/gi, '-')}.log`
    link.click()
    URL.revokeObjectURL(url)
  }

  const state = paused ? 'paused' : connection
  return <section className={cn('min-w-0 bg-sidebar text-sidebar-foreground', docked
    ? 'flex h-full min-h-52 flex-col' : 'overflow-hidden rounded-[var(--radius-md)] border border-border-strong shadow-[var(--shadow-panel)]')} aria-label={`${title} live terminal`}>
    <div className="flex shrink-0 flex-wrap items-center justify-between gap-3 border-b border-sidebar-raised bg-sidebar-raised px-3 py-2.5">
      <div className="flex min-w-0 items-center gap-2">
        <TerminalSquare className="size-4 shrink-0 text-accent" aria-hidden="true" />
        <span className="truncate font-mono text-xs font-semibold">{title}</span>
        <span className={cn('inline-flex items-center gap-1.5 rounded-full px-2 py-1 font-mono text-[0.625rem] uppercase tracking-[0.08em]', state === 'live' ? 'bg-success-soft text-success' : state === 'paused' ? 'bg-warning-soft text-warning' : ['polling', 'snapshot'].includes(state) ? 'bg-info-soft text-info' : 'bg-danger-soft text-danger')} role="status">
          {state === 'live' ? <Wifi className="size-3" aria-hidden="true" /> : state === 'polling' ? <RefreshCw className="size-3" aria-hidden="true" /> : state === 'snapshot' ? <FileText className="size-3" aria-hidden="true" /> : <WifiOff className="size-3" aria-hidden="true" />}{state}
        </span>
      </div>
      <div className="flex flex-wrap items-center gap-1" role="group" aria-label="Terminal controls">
        {openTerminal && (streamUrl || releaseOutput) && !docked && <Button type="button" variant="ghost" size="sm"
          aria-label="Dock terminal" title="Dock terminal" className="min-h-8 w-8 p-0 text-sidebar-muted hover:bg-sidebar hover:text-sidebar-foreground"
          onClick={() => {
            openTerminal({ title, streamUrl, releaseOutput, initialEntries: latestEntries, redactionNote })
            onDock?.()
          }}><PanelBottom className="size-4" aria-hidden="true" /></Button>}
        <Button variant="ghost" size="sm" aria-pressed={paused} onClick={togglePaused} className="text-sidebar-muted hover:bg-sidebar hover:text-sidebar-foreground">
          {paused ? <Play className="size-3.5" aria-hidden="true" /> : <Pause className="size-3.5" aria-hidden="true" />}{paused ? 'Resume' : 'Pause'}
        </Button>
        <Button variant="ghost" size="sm" aria-pressed={follow} onClick={() => setFollow((value) => !value)} className="text-sidebar-muted hover:bg-sidebar hover:text-sidebar-foreground">
          <ArrowDownToLine className="size-3.5" aria-hidden="true" />Follow
        </Button>
        <Button variant="ghost" size="sm" onClick={copyOutput} className="text-sidebar-muted hover:bg-sidebar hover:text-sidebar-foreground">
          {copied ? <Check className="size-3.5" aria-hidden="true" /> : <Copy className="size-3.5" aria-hidden="true" />}{copied ? 'Copied' : 'Copy'}
        </Button>
        <Button variant="ghost" size="sm" onClick={downloadOutput} className="text-sidebar-muted hover:bg-sidebar hover:text-sidebar-foreground">
          <Download className="size-3.5" aria-hidden="true" />Save
        </Button>
      </div>
    </div>

    <div className="grid shrink-0 gap-2 border-b border-sidebar-raised px-3 py-2.5 lg:grid-cols-[minmax(0,1fr)_minmax(15rem,22rem)] lg:items-center">
      <div className="scroll-cue flex min-w-0 gap-1 overflow-x-auto" role="group" aria-label="Log sources">
        <SourceButton selected={activeSource === 'all'} onClick={() => setSource('all')}>All sources</SourceButton>
        {sources.map((item) => <SourceButton key={item} selected={activeSource === item} onClick={() => setSource(item)}>{item}</SourceButton>)}
      </div>
      <div className="relative min-w-0">
        <Search className="pointer-events-none absolute left-3 top-1/2 size-3.5 -translate-y-1/2 text-sidebar-muted" aria-hidden="true" />
        <Input label="Filter terminal output" hideLabel value={filter} onChange={(event) => setFilter(event.target.value)} placeholder="Filter output" className="h-[var(--control-md)] border-sidebar-raised bg-sidebar pl-9 font-mono text-xs text-sidebar-foreground placeholder:text-sidebar-muted hover:border-border-strong" />
      </div>
    </div>

    <div ref={viewportRef} role="log" aria-label="Log output" tabIndex={0} onScroll={follow ? stopFollowingWhenScrolledUp : undefined} aria-live={follow ? 'polite' : 'off'} aria-relevant="additions text" className={cn('scroll-cue overflow-auto overscroll-contain bg-sidebar py-2 font-mono text-xs leading-5 focus-visible:outline-offset-[-2px]', docked ? 'min-h-16 flex-1' : compact ? 'h-[var(--terminal-height-compact)]' : 'h-[var(--terminal-height)]')}>
      {lines.length ? lines.map((line, index) => <div key={line.key} className={cn('group grid min-w-max grid-cols-[3.5rem_minmax(0,1fr)] px-3 hover:bg-sidebar-raised/70', line.header && 'mt-2 bg-sidebar-raised/45 py-1')}>
        <span className="select-none pr-3 text-right text-sidebar-muted/60" aria-hidden="true">{line.header ? '' : index + 1}</span>
        <code className={cn('whitespace-pre pr-6', line.unavailable && 'text-warning')}>{line.header ? <span className="font-semibold text-accent">{line.text}</span> : highlightLine(line.text, search)}</code>
      </div>) : <div className="grid h-full place-items-center px-6 text-center text-sidebar-muted"><div><TerminalSquare className="mx-auto size-5" aria-hidden="true" /><p className="mt-3 font-sans text-sm font-semibold text-sidebar-foreground">No matching output</p><p className="mt-1 font-sans text-xs">Change the source or filter while the stream stays connected.</p></div></div>}
    </div>
    <div className="flex shrink-0 flex-wrap items-center justify-between gap-2 border-t border-sidebar-raised bg-sidebar-raised px-3 py-2 font-mono text-[0.625rem] text-sidebar-muted">
      <span>{lines.filter((line) => !line.header).length} lines · {entries.length} sources</span>
      <span>{redactionNote} · refresh {STREAM_REFRESH_SECONDS}s</span>
    </div>
  </section>
}

function SourceButton({ selected, onClick, children }) {
  return <button type="button" aria-pressed={selected} onClick={onClick} className={cn('min-h-8 shrink-0 rounded-[var(--radius-sm)] px-3 font-mono text-[0.6875rem] font-semibold transition-colors duration-[var(--duration-fast)]', selected ? 'bg-accent-soft text-accent-strong' : 'text-sidebar-muted hover:bg-sidebar-raised hover:text-sidebar-foreground')}>{children}</button>
}

function literalSearch(filter) {
  const needle = filter.trim().replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
  return needle ? new RegExp(`(${needle})`, 'iu') : null
}

function buildLines(entries, source, search) {
  const visible = source === 'all' ? entries : entries.filter((entry) => entry.source === source)
  return visible.flatMap((entry, entryIndex) => {
    const header = visible.length > 1 ? [{ key: `${entry.source}-header`, text: `${entry.project_name ? `${entry.project_name} / ` : ''}${entry.environment_name ? `${entry.environment_name} / ` : ''}${entry.source}`, header: true }] : []
    const rawLines = entry.available ? entry.logs?.split(/\r?\n/) || [] : [`[unavailable] ${entry.detail || 'This source is not connected.'}`]
    const content = rawLines.map(stripAnsi).filter((line) => !search || search.test(line)).map((text, lineIndex) => ({ key: `${entry.source}-${entryIndex}-${lineIndex}-${text}`, text, unavailable: !entry.available }))
    return content.length ? [...header, ...content] : []
  })
}

function highlightLine(line, search) {
  if (!search) return highlightLogTokens(line)
  return line.split(search).map((part, index) => index % 2
    ? <mark key={index} className="rounded-sm bg-accent-soft text-accent-strong">{part}</mark>
    : <span key={index}>{highlightLogTokens(part)}</span>)
}

function highlightLogTokens(line) {
  const tokens = line.split(/(\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?Z|\b(?:TRACE|DEBUG|INFO|WARN|ERROR|FATAL)\b|\b(?:GET|POST|PUT|PATCH|DELETE|HEAD|OPTIONS)\b|\bstatus=\d{3}\b|\[(?:source|validate|build|stage|verify|promote)\]|\b(?:cargo|npm|pnpm|yarn|docker|git|kubectl|helm)\b|\bexit(?:ed)?(?: with)? (?:code|status)[=: ]+\d+\b)/gi)
  return tokens.map((token, index) => {
    let className = 'text-sidebar-foreground'
    if (/^\d{4}-/.test(token)) className = 'text-sidebar-muted'
    else if (/^(TRACE|DEBUG)$/i.test(token)) className = 'text-subtle'
    else if (/^INFO$/i.test(token)) className = 'text-info'
    else if (/^WARN$/i.test(token)) className = 'text-warning'
    else if (/^(ERROR|FATAL)$/i.test(token)) className = 'font-semibold text-danger'
    else if (/^(GET|POST|PUT|PATCH|DELETE|HEAD|OPTIONS)$/i.test(token)) className = 'font-semibold text-accent'
    else if (/^status=/.test(token)) {
      const status = Number(token.slice(7))
      className = status >= 500 ? 'font-semibold text-danger' : status >= 400 ? 'font-semibold text-warning' : 'font-semibold text-success'
    }
    else if (/^\[(source|validate|build|stage|verify|promote)\]$/i.test(token)) className = 'font-semibold text-accent'
    else if (/^(cargo|npm|pnpm|yarn|docker|git|kubectl|helm)$/i.test(token)) className = 'font-semibold text-info'
    else if (/^exit(?:ed)?(?: with)? (code|status)/i.test(token)) className = /[=: ]0$/.test(token) ? 'font-semibold text-success' : 'font-semibold text-danger'
    return <span key={`${token}-${index}`} className={className}>{token}</span>
  })
}

function stripAnsi(value) {
  return value.replace(ANSI_ESCAPE, '')
}
