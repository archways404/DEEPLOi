import { useQuery } from '@tanstack/react-query'
import { ArrowRight, Boxes, CircleGauge, FolderGit2, Plus, TriangleAlert } from 'lucide-react'
import { Link } from 'react-router'
import { queries } from '../lib/api'
import { Card, EmptyState, ErrorState, LoadingState, Status } from '../components/ui'
import { formatTime, shortSha } from '../lib/utils'

export function DashboardPage() {
  const dashboard = useQuery({ queryKey: ['dashboard'], queryFn: queries.dashboard, refetchInterval: 15_000 })
  const diagnostics = useQuery({ queryKey: ['diagnostics'], queryFn: queries.diagnostics, staleTime: 30_000 })
  if (dashboard.isLoading) return <LoadingState label="Loading operations" />
  if (dashboard.error) return <ErrorState error={dashboard.error} retry={dashboard.refetch} />
  const { counts, recent_releases: releases } = dashboard.data
  return <div className="space-y-8"><header className="flex flex-wrap items-end justify-between gap-4"><div><p className="text-sm font-semibold text-accent">Control plane</p><h1 className="mt-2 max-w-[18ch] text-4xl font-semibold tracking-[-0.035em] sm:text-5xl">Deployment state at a glance.</h1><p className="mt-3 max-w-2xl text-sm leading-6 text-muted">Healthy candidates, active traffic, and failed work are separated so promotion remains an explicit decision.</p></div><Link to="/projects/import" className="inline-flex min-h-10 items-center gap-2 rounded-[var(--radius-sm)] bg-accent px-4 text-sm font-semibold text-canvas hover:bg-accent-strong"><Plus className="size-4" />Import project</Link></header>
    <section className="grid gap-4 lg:grid-cols-[1.7fr_1fr]"><Card className="min-h-72 p-0"><div className="flex items-center justify-between border-b px-5 py-4"><div><h2 className="font-semibold">Current work</h2><p className="mt-1 text-xs text-muted">Releases ordered by the latest activity</p></div><span className="flex items-center gap-2 text-xs text-muted"><CircleGauge className="size-4" />{counts.running_jobs} in progress</span></div>{releases.length ? <div className="divide-y">{releases.map((release) => <div key={release.id} className="grid gap-3 px-5 py-4 sm:grid-cols-[1fr_auto] sm:items-center"><div className="min-w-0"><p className="truncate text-sm font-semibold">{release.project_name} <span className="font-normal text-muted">in {release.environment_name}</span></p><p className="mt-1 font-mono text-xs text-muted">{shortSha(release.commit_sha)} · {formatTime(release.created_at)}</p></div><Status value={release.status} /></div>)}</div> : <EmptyState icon={Boxes} title="No releases yet" description="Import a repository, define an environment, then queue the first immutable release." action={<Link to="/projects/import" className="text-sm font-semibold text-accent hover:text-accent-strong">Import a project</Link>} />}</Card>
      <div className="grid gap-4"><Card className="bg-surface-raised"><div className="flex items-center justify-between"><div><p className="text-xs font-semibold uppercase tracking-[0.12em] text-muted">System readiness</p><p className="mt-3 text-3xl font-semibold">{diagnostics.data?.ready ? 'Ready' : 'Needs attention'}</p></div>{diagnostics.data?.ready ? <CircleGauge className="size-8 text-accent" /> : <TriangleAlert className="size-8 text-warning" />}</div><p className="mt-4 text-sm leading-6 text-muted">{diagnostics.data?.ready ? 'Database and local runtime dependencies are responding.' : 'Open settings to review unavailable runtime dependencies.'}</p><Link to="/settings" className="mt-5 inline-flex items-center gap-1 text-sm font-semibold text-accent hover:text-accent-strong">Review readiness <ArrowRight className="size-4" /></Link></Card><div className="grid grid-cols-2 gap-4"><Metric icon={FolderGit2} value={counts.projects} label="Projects" /><Metric icon={Boxes} value={counts.active_deployments} label="Active" /><Metric icon={TriangleAlert} value={counts.failed_jobs} label="Failed jobs" tone={counts.failed_jobs ? 'danger' : undefined} /><Metric icon={CircleGauge} value={counts.running_jobs} label="Running" /></div></div></section>
  </div>
}

function Metric({ icon: Icon, value, label, tone }) {
  return <Card className="p-4"><Icon className={`size-4 ${tone === 'danger' ? 'text-danger' : 'text-muted'}`} /><p className="mt-4 text-2xl font-semibold">{value}</p><p className="mt-1 text-xs text-muted">{label}</p></Card>
}
