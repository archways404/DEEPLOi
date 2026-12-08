import { useQuery } from '@tanstack/react-query'
import { Activity, AlertTriangle, ArrowRight, CheckCircle2, CircleGauge, CloudCog, Container, GitCommit, Route, ShieldCheck, Wrench } from 'lucide-react'
import { Link, useSearchParams } from 'react-router'
import { Card, EmptyState, ErrorState, LoadingState } from '../components/ui'
import { queries } from '../lib/api'
import { cn, formatTime } from '../lib/utils'

const severities = [
  ['all', 'All severities'],
  ['critical', 'Critical'],
  ['warning', 'Warning'],
]

const categories = [
  ['all', 'All categories'],
  ['release', 'Releases'],
  ['runtime', 'Runtime'],
  ['route', 'Routes'],
  ['update', 'Updates'],
  ['cluster', 'Clusters'],
  ['job', 'Jobs'],
  ['backup', 'Backups'],
]

const kindIcons = { release: GitCommit, runtime: Container, route: Route, cluster: CloudCog, job: Activity }

export function IssuesPage() {
  const [searchParams, setSearchParams] = useSearchParams()
  const severity = severities.find(([value]) => value === searchParams.get('severity'))?.[0] || 'all'
  const category = categories.find(([value]) => value === searchParams.get('category'))?.[0] || 'all'
  const query = useQuery({ queryKey: ['issues'], queryFn: queries.issues, refetchInterval: 10_000 })

  function setFilter(key, value) {
    const next = new URLSearchParams(searchParams)
    if (value === 'all') next.delete(key)
    else next.set(key, value)
    setSearchParams(next, { preventScrollReset: true })
  }

  if (query.isLoading) return <LoadingState label="Prioritizing operational issues" />
  if (query.error) return <ErrorState error={query.error} retry={query.refetch} />

  const { counts, items, score } = query.data
  const visible = items.filter((issue) => (severity === 'all' || issue.severity === severity)
    && (category === 'all' || issue.kind === category))
  return <div className="space-y-6 signal-in">
    <header className="grid gap-5 xl:grid-cols-[minmax(0,1fr)_auto] xl:items-end">
      <div>
        <div className="mb-3 flex items-center gap-3"><span className="font-mono text-[0.6875rem] font-semibold uppercase tracking-[0.16em] text-accent">Operational triage</span><span className="h-px w-10 bg-border-strong" /></div>
        <h1 className="text-4xl font-semibold tracking-[-0.045em] sm:text-5xl">Issues that need a decision</h1>
        <p className="mt-3 max-w-[70ch] text-sm leading-6 text-muted">Release, runtime, route, job, and cluster failures are ranked in one queue with a concrete next action. Start at the top; healthy systems stay out of the way.</p>
      </div>
      <p className="font-mono text-xs text-muted">Refreshed {formatTime(query.data.generated_at)}</p>
    </header>

    <section className="grid gap-4 xl:grid-cols-[minmax(0,1.35fr)_minmax(20rem,0.65fr)]" aria-labelledby="reliability-heading">
      <Card className="overflow-hidden p-0" tone="raised">
        <div className="grid gap-6 p-5 sm:grid-cols-[auto_minmax(0,1fr)] sm:items-center sm:p-6">
          <ReliabilityGauge score={score} />
          <div>
            <p className="font-mono text-[0.6875rem] font-semibold uppercase tracking-[0.12em] text-muted">Current reliability signal</p>
            <h2 id="reliability-heading" className="mt-2 text-2xl font-semibold tracking-tight">{counts.total ? `${counts.total} issue${counts.total === 1 ? '' : 's'} across the control plane` : 'No active issues detected'}</h2>
            <p className="mt-2 max-w-[58ch] text-sm leading-6 text-muted">The score is a prioritization aid, not an SLA: critical issues weigh more than warnings, while resolved state disappears on the next refresh.</p>
          </div>
        </div>
        <div className="grid border-t sm:grid-cols-3">
          <Signal label="Critical" value={counts.critical} tone="critical" />
          <Signal label="Warning" value={counts.warning} tone="warning" />
          <Signal label="Tracked" value={counts.total} />
        </div>
      </Card>
      <Card tone="inset">
        <div className="flex items-center gap-2"><ShieldCheck className="size-4 text-accent" aria-hidden="true" /><h2 className="font-semibold">Triage path</h2></div>
        <div className="mt-5 grid gap-3">
          <PathStep index="01" label="Detect" detail="Observed state becomes one ranked issue." />
          <PathConnector />
          <PathStep index="02" label="Explain" detail="Context and likely recovery boundary stay attached." />
          <PathConnector />
          <PathStep index="03" label="Act" detail="The issue links to the exact operator workspace." />
        </div>
      </Card>
    </section>

    <section aria-labelledby="issue-queue-heading">
      <div className="mb-4 grid gap-3">
        <div><p className="font-mono text-[0.6875rem] font-semibold uppercase tracking-[0.14em] text-muted">Decision queue</p><h2 id="issue-queue-heading" className="mt-2 text-2xl font-semibold">Prioritized recovery work</h2></div>
        <div className="flex flex-wrap gap-2">
          <IssueFilters label="Severity" options={severities} selected={severity} onChange={(value) => setFilter('severity', value)} />
          <IssueFilters label="Category" options={categories} selected={category} onChange={(value) => setFilter('category', value)} />
        </div>
        <p className="text-xs text-muted" role="status">Showing {visible.length} of {items.length} listed issues</p>
      </div>
      {visible.length ? <div className="grid gap-3">{visible.map((issue, index) => <IssueCard key={issue.id} issue={issue} index={index} />)}</div> : <EmptyState icon={CheckCircle2} title={counts.total ? 'No issues match these filters' : 'The decision queue is clear'} description={counts.total ? 'Change the severity or category to see more issues.' : 'DEEPLOi has not observed a failed release, unhealthy service, unreconciled route, failed background job, or disconnected cluster.'} />}
    </section>

    <section className="grid gap-4 lg:grid-cols-2">
      <Card tone="inset"><div className="flex items-start gap-3"><CircleGauge className="mt-0.5 size-5 text-accent" aria-hidden="true" /><div><h2 className="font-semibold">Need the raw signal?</h2><p className="mt-2 text-sm leading-6 text-muted">Open live requests, container output, host resources, and database pressure without leaving the control plane.</p><Link className="mt-4 inline-flex min-h-10 items-center gap-2 text-sm font-semibold text-accent-strong hover:underline" to="/observability">Open observability <ArrowRight className="size-4" aria-hidden="true" /></Link></div></div></Card>
      <Card tone="inset"><div className="flex items-start gap-3"><Wrench className="mt-0.5 size-5 text-accent" aria-hidden="true" /><div><h2 className="font-semibold">Verify the recovery boundary</h2><p className="mt-2 text-sm leading-6 text-muted">Review runtime dependencies, managed-route readiness, failed work, and the latest control-plane snapshot before calling a release safe.</p><Link className="mt-4 inline-flex min-h-10 items-center gap-2 text-sm font-semibold text-accent-strong hover:underline" to="/settings">Open readiness checks <ArrowRight className="size-4" aria-hidden="true" /></Link></div></div></Card>
    </section>
  </div>
}

function IssueFilters({ label, options, selected, onChange }) {
  return <div role="group" aria-label={label} className="flex max-w-full flex-wrap gap-1 rounded-[var(--radius-sm)] border bg-surface-inset p-1">
    {options.map(([value, optionLabel]) => <button key={value} type="button" aria-pressed={selected === value} onClick={() => onChange(value)} className={cn('min-h-9 shrink-0 rounded-[calc(var(--radius-sm)-0.125rem)] px-3 text-xs font-semibold text-muted transition-colors hover:text-foreground', selected === value && 'bg-surface-raised text-foreground shadow-sm')}>{optionLabel}</button>)}
  </div>
}

function IssueCard({ issue, index }) {
  const Icon = kindIcons[issue.kind] || AlertTriangle
  const critical = issue.severity === 'critical'
  return <Link to={issue.href} className="group grid gap-4 rounded-[var(--radius-lg)] border bg-surface p-5 transition-[background-color,border-color,transform] duration-[var(--duration-fast)] hover:-translate-y-0.5 hover:border-accent/60 hover:bg-surface-raised motion-reduce:transform-none sm:grid-cols-[auto_minmax(0,1fr)_auto] sm:items-start" style={{ animationDelay: `${Math.min(index, 6) * 45}ms` }}>
    <span className={cn('grid size-10 place-items-center rounded-[var(--radius-sm)]', critical ? 'bg-danger-soft text-danger' : 'bg-warning-soft text-warning')}><Icon className="size-5" aria-hidden="true" /></span>
    <div className="min-w-0">
      <div className="flex flex-wrap items-center gap-2"><span className={cn('rounded-full px-2 py-1 font-mono text-[0.625rem] font-semibold uppercase tracking-[0.08em]', critical ? 'bg-danger-soft text-danger' : 'bg-warning-soft text-warning')}>{issue.severity}</span><span className="font-mono text-[0.6875rem] uppercase tracking-[0.08em] text-muted">{issue.kind}</span><span className="text-xs text-muted">{issue.context}</span></div>
      <h3 className="mt-3 text-lg font-semibold tracking-tight group-hover:text-accent-strong">{issue.title}</h3>
      <p className="mt-2 text-sm leading-6 text-muted">{issue.summary}</p>
      <div className="mt-4 flex items-start gap-3 rounded-[var(--radius-sm)] border bg-surface-inset px-3 py-3"><Wrench className="mt-0.5 size-3.5 shrink-0 text-accent" aria-hidden="true" /><div><p className="text-xs font-semibold">Recommended next step</p><p className="mt-1 text-xs leading-5 text-muted">{issue.suggestion}</p></div></div>
    </div>
    <div className="flex items-center justify-between gap-3 sm:block sm:text-right"><p className="font-mono text-[0.6875rem] text-muted">{formatTime(issue.occurred_at)}</p><span className="mt-3 inline-flex items-center gap-1 text-xs font-semibold text-accent">Open <ArrowRight className="size-3.5 transition-transform group-hover:translate-x-0.5 motion-reduce:transition-none" aria-hidden="true" /></span></div>
  </Link>
}

function ReliabilityGauge({ score }) {
  const radius = 42
  const circumference = Math.PI * 2 * radius
  const progress = Math.max(0, Math.min(1, score / 100))
  const color = score >= 85 ? 'var(--success)' : score >= 60 ? 'var(--warning)' : 'var(--danger)'
  return <svg className="size-32 shrink-0" viewBox="0 0 108 108" role="img" aria-label={`Reliability score ${score} out of 100`}><circle cx="54" cy="54" r={radius} fill="none" stroke="var(--surface-inset)" strokeWidth="8" /><circle cx="54" cy="54" r={radius} fill="none" stroke={color} strokeWidth="8" strokeLinecap="round" strokeDasharray={`${circumference * progress} ${circumference}`} transform="rotate(-90 54 54)" className="transition-[stroke-dasharray] duration-[var(--duration-chart)] motion-reduce:transition-none" /><text x="54" y="53" textAnchor="middle" fill="var(--text)" fontFamily="var(--font-mono)" fontSize="22" fontWeight="700">{score}</text><text x="54" y="69" textAnchor="middle" fill="var(--text-muted)" fontFamily="var(--font-mono)" fontSize="7">RELIABILITY</text></svg>
}

function Signal({ label, value, tone }) { return <div className="border-t px-5 py-4 first:border-t-0 sm:border-l sm:border-t-0 sm:first:border-l-0"><p className="text-xs font-medium text-muted">{label}</p><p className={cn('mt-2 font-mono text-2xl font-semibold tabular', tone === 'critical' && 'text-danger', tone === 'warning' && 'text-warning')}>{value}</p></div> }
function PathStep({ index, label, detail }) { return <div className="flex items-start gap-3"><span className="grid size-9 shrink-0 place-items-center rounded-[var(--radius-sm)] border bg-surface font-mono text-[0.6875rem] font-semibold text-accent">{index}</span><div><p className="text-xs font-semibold">{label}</p><p className="mt-1 text-[0.6875rem] leading-5 text-muted">{detail}</p></div></div> }
function PathConnector() { return <div className="ml-[1.1rem] h-4 w-px bg-border-strong" aria-hidden="true" /> }
