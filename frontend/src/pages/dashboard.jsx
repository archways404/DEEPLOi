import { useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { ArrowRight, Boxes, CloudCog, FolderGit2, Play, RotateCcw, ShieldAlert, XCircle } from 'lucide-react'
import { Link } from 'react-router'
import { api, queries } from '../lib/api'
import { Button, Card, EmptyState, ErrorState, LoadingState, Status } from '../components/ui'
import { formatTime, shortSha } from '../lib/utils'
import { ProjectGroupCard } from './project-groups'
import { useAuth } from '../app/providers'

export function DashboardPage() {
  const { bootstrap, user } = useAuth()
  const publicDemo = Boolean(bootstrap?.public_demo)
  const [previewStatus, setPreviewStatus] = useState('ready')
  const dashboard = useQuery({ queryKey: ['dashboard'], queryFn: queries.dashboard, refetchInterval: 15_000 })
  const diagnostics = useQuery({ queryKey: ['diagnostics'], queryFn: queries.diagnostics, staleTime: 30_000 })
  if (dashboard.isLoading) return <LoadingState label="Loading overview" />
  if (dashboard.error) return <ErrorState error={dashboard.error} retry={dashboard.refetch} />
  const { counts, recent_releases: releases, project_groups: projects = [], demo_mode: demoMode } = dashboard.data

  return <div className="space-y-7">
    <header className="flex flex-wrap items-center justify-between gap-4">
      <h1 className="text-4xl font-semibold tracking-tight">Overview</h1>
      {!demoMode && <Link to="/projects?create=true" className="inline-flex min-h-10 items-center rounded-[var(--radius-sm)] bg-accent px-4 text-sm font-semibold text-accent-ink hover:bg-accent-strong">Create project</Link>}
    </header>

    {(publicDemo || (!demoMode && user?.role === 'owner' && counts.active_deployments === 0)) && <Card className="flex flex-wrap items-center justify-between gap-4">
      <div>
        <h2 className="text-lg font-semibold">Deploy your first app</h2>
        <p className="mt-1 text-sm text-muted">{publicDemo ? "Walk through a simulated Docker deployment." : "Start with a sample Docker app or connect your own source."}</p>
      </div>
      <div className="flex flex-wrap gap-2">
        <Link to="/sample-deployment" className="inline-flex min-h-10 items-center gap-2 rounded-[var(--radius-sm)] bg-accent px-4 text-sm font-semibold text-accent-ink hover:bg-accent-strong">Try a sample app <ArrowRight className="size-4" aria-hidden="true" /></Link>
        {!publicDemo && <Link to="/projects/import?guide=true" className="inline-flex min-h-10 items-center rounded-[var(--radius-sm)] border px-4 text-sm font-semibold hover:bg-surface-raised">Start deployment</Link>}
      </div>
    </Card>}

    {publicDemo && <Card className="flex flex-wrap items-center justify-between gap-4">
      <div>
        <h2 className="text-balance text-lg font-semibold">Review a pull request preview</h2>
        <p className="mt-1 text-pretty text-sm text-muted">Follow a reviewed commit from an isolated namespace to an HTTPS link and cleanup.</p>
      </div>
      <Link to="/demo/preview" className="inline-flex min-h-10 items-center gap-2 rounded-[var(--radius-sm)] border px-4 text-sm font-semibold hover:bg-surface-raised">Try the preview walkthrough <ArrowRight className="size-4" aria-hidden="true" /></Link>
    </Card>}

    <section aria-label="Totals" className="grid grid-cols-2 gap-3 xl:grid-cols-4">
      <Metric icon={FolderGit2} value={counts.projects} label="Projects" to="/projects" />
      <Metric icon={Boxes} value={counts.active_deployments} label="Active deployments" to="/deployments" />
      <Metric icon={CloudCog} value={counts.connected_clusters} label="Connected clusters" to="/clusters" />
      <Metric icon={ShieldAlert} value={counts.failed_jobs} label="Failed jobs" to="/issues" danger={counts.failed_jobs > 0} />
    </section>

    <section aria-labelledby="overview-projects" className="space-y-3">
      <div className="flex items-center justify-between gap-3">
        <h2 id="overview-projects" className="text-lg font-semibold">Projects</h2>
        <Link to="/projects" className="inline-flex min-h-9 items-center gap-2 text-sm font-semibold text-accent">View projects <ArrowRight className="size-4" aria-hidden="true" /></Link>
      </div>
      {projects.length > 0 ? <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
        {projects.slice(0, 6).map((project) => <ProjectGroupCard key={project.id} project={project} />)}
      </div> : <p className="text-sm text-muted">{counts.projects > 0 ? 'Open Projects to see your ungrouped sources.' : 'No projects yet.'}</p>}
    </section>

    <div className="grid gap-4 xl:grid-cols-[minmax(0,1.4fr)_minmax(17rem,0.6fr)]">
      <Card className="overflow-hidden p-0">
        <div className="flex items-center justify-between gap-3 border-b px-4 py-3">
          <h2 className="font-semibold">Recent releases</h2>
          <span className="text-xs text-muted">{counts.running_jobs} jobs in progress</span>
        </div>
        {releases.length ? <div className="divide-y">{releases.slice(0, 8).map((release) => {
          let status = release.status
          if (publicDemo && release.id === 'demo-release-candidate') status = previewStatus
          if (publicDemo && release.id === 'demo-release-active' && previewStatus === 'active') status = 'retired'
          const content = <><span className="min-w-0">
            <span className="block break-words text-sm font-semibold">{release.group_name && `${release.group_name} / `}{release.project_name} <span className="font-normal text-muted">· {release.environment_name}</span></span>
            <span className="mt-1 block font-mono text-xs text-muted">{shortSha(release.commit_sha)} · {formatTime(release.created_at)}</span>
          </span><Status value={status} /></>
          const row = 'flex min-h-14 flex-wrap items-center justify-between gap-3 px-4 py-3'
          return release.project_id
            ? <Link key={release.id} to={`/projects/${release.project_id}/releases/${release.id}`} className={row + ' hover:bg-surface-raised'}>{content}</Link>
            : <div key={release.id} className={row}>{content}</div>
        })}</div> : <EmptyState icon={Boxes} title="No releases yet" action={<Link to="/applications?deploy=true" className="inline-flex min-h-9 items-center text-sm font-semibold text-accent">Deploy an application</Link>} />}
      </Card>
      <Card className="h-fit">
        <div className="flex flex-wrap items-center justify-between gap-3"><h2 className="font-semibold">Control plane</h2><Status value={demoMode ? 'simulated' : diagnostics.isPending ? 'pending' : diagnostics.data?.ready ? 'ready' : 'manual_action_required'} /></div>
        {!publicDemo && <Link to="/settings" className="mt-3 inline-flex min-h-9 items-center gap-2 text-sm font-semibold text-accent">Readiness and recovery <ArrowRight className="size-4" aria-hidden="true" /></Link>}
        {publicDemo ? <PublicReleaseSimulator status={previewStatus} onChange={setPreviewStatus} /> : demoMode && <DemoControls />}
      </Card>
    </div>
  </div>
}

const sampleOutcomes = {
  ready: { label: 'Candidate ready', detail: 'The sample image built successfully and passed readiness checks.' },
  active: { label: 'Candidate promoted', detail: 'The sample route now points to the new release.' },
  failed: { label: 'Build failed', detail: 'Dependency installation failed. The previous sample release is still serving traffic.' },
}

function PublicReleaseSimulator({ status, onChange }) {
  const outcome = sampleOutcomes[status]
  return <section aria-labelledby="demo-scenario" className="mt-5 grid gap-3 border-t pt-4">
    <h3 id="demo-scenario" className="text-sm font-semibold">Release simulator</h3>
    <div role="status" className="rounded-[var(--radius-sm)] bg-surface-inset p-3">
      <p className="text-sm font-semibold">{outcome.label}</p>
      <p className="mt-1 text-xs leading-5 text-muted">{outcome.detail}</p>
    </div>
    <Button size="sm" onClick={() => onChange('active')}><Play className="size-3.5" />Simulate promotion</Button>
    <Button size="sm" variant="secondary" onClick={() => onChange('failed')}><XCircle className="size-3.5" />Simulate build failure</Button>
    <Button size="sm" variant="ghost" onClick={() => onChange('ready')}><RotateCcw className="size-3.5" />Reset scenario</Button>
  </section>
}

function DemoControls() {
  const client = useQueryClient()
  const mutation = useMutation({ mutationFn: (action) => api('/demo/action', { method: 'POST', body: { action } }), onSuccess: () => { client.invalidateQueries({ queryKey: ['dashboard'] }); client.invalidateQueries({ queryKey: ['jobs'] }); client.invalidateQueries({ queryKey: ['audit'] }) } })
  return <div className="mt-5 border-t pt-4"><p className="mb-3 text-xs font-semibold text-muted">Run a simulated outcome</p><div className="grid gap-2"><Button size="sm" loading={mutation.isPending} onClick={() => mutation.mutate('promote')}><Play className="size-3.5" />Promote candidate</Button><Button size="sm" variant="secondary" disabled={mutation.isPending} onClick={() => mutation.mutate('fail')}><XCircle className="size-3.5" />Simulate failure</Button><Button size="sm" variant="ghost" disabled={mutation.isPending} onClick={() => mutation.mutate('reset')}><RotateCcw className="size-3.5" />Reset scenario</Button></div>{mutation.error && <p className="mt-3 text-xs text-danger">{mutation.error.message}</p>}</div>
}

function Metric({ icon: Icon, value, label, to, danger }) {
  return <Link to={to} className="grid min-w-0 gap-2 rounded-[var(--radius-md)] border bg-surface px-4 py-3 hover:border-border-strong hover:bg-surface-raised">
    <Icon className={`size-4 ${danger ? 'text-danger' : 'text-muted'}`} aria-hidden="true" />
    <span className="text-2xl font-semibold tabular-nums">{value}</span>
    <span className="text-xs text-muted">{label}</span>
  </Link>
}
