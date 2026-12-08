import { useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { ArrowRight, Boxes, CloudCog, FolderGit2, GitPullRequest, LockKeyhole, Play, RotateCcw, ShieldAlert, XCircle } from 'lucide-react'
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
  const diagnostics = useQuery({ queryKey: ['diagnostics'], queryFn: queries.diagnostics, enabled: !publicDemo, staleTime: 30_000 })
  if (dashboard.isLoading) return <LoadingState label="Loading overview" />
  if (dashboard.error) return <ErrorState error={dashboard.error} retry={dashboard.refetch} />
  const { counts, recent_releases: releases, project_groups: projects = [], demo_mode: demoMode } = dashboard.data

  return <div className="space-y-7">
    <header className="flex flex-wrap items-center justify-between gap-4">
      <h1 className="text-4xl font-semibold tracking-tight">Overview</h1>
      {!demoMode && <Link to="/projects?create=true" className="inline-flex min-h-10 items-center rounded-[var(--radius-sm)] bg-accent px-4 text-sm font-semibold text-accent-ink hover:bg-accent-strong">Create project</Link>}
    </header>

    {!demoMode && user?.role === 'owner' && counts.active_deployments === 0 && <Card className="console-feature flex flex-wrap items-center justify-between gap-4">
      <div>
        <h2 className="text-xl font-semibold">Deploy your first app</h2>
        <p className="mt-1 text-sm text-muted">Start with a sample Docker app or connect your own source.</p>
      </div>
      <div className="flex flex-wrap gap-2">
        <Link to="/sample-deployment" className="inline-flex min-h-10 items-center gap-2 rounded-[var(--radius-sm)] bg-accent px-4 text-sm font-semibold text-accent-ink hover:bg-accent-strong">Try a sample app <ArrowRight className="size-4" aria-hidden="true" /></Link>
        <Link to="/projects/import?guide=true" className="inline-flex min-h-10 items-center rounded-[var(--radius-sm)] border px-4 text-sm font-semibold hover:bg-surface-raised">Start deployment</Link>
      </div>
    </Card>}

    <section aria-label="Totals" className="grid grid-cols-2 gap-px overflow-hidden rounded-[var(--radius-md)] border bg-border lg:grid-cols-4">
      <Metric icon={FolderGit2} value={counts.projects} label="Projects" to="/projects" />
      <Metric icon={Boxes} value={counts.active_deployments} label="Active deployments" to="/deployments" />
      <Metric icon={CloudCog} value={counts.connected_clusters} label="Connected clusters" to="/clusters" />
      <Metric icon={ShieldAlert} value={counts.failed_jobs} label="Failed jobs" to="/issues" danger={counts.failed_jobs > 0} />
    </section>

    <div className="grid items-start gap-4 xl:grid-cols-[minmax(0,1.6fr)_minmax(16rem,1fr)]">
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
            <span className="block break-words text-sm font-semibold">{release.group_name && `${release.group_name} / `}{release.project_name} <span className="ml-1 font-normal text-muted">{release.environment_name}</span></span>
            <span className="mt-1 block font-mono text-xs text-muted">{shortSha(release.commit_sha)} <span className="ml-1">{formatTime(release.created_at)}</span></span>
          </span><Status value={status} /></>
          const row = 'flex min-h-14 flex-wrap items-center justify-between gap-3 px-4 py-3 transition-colors'
          return release.project_id
            ? <Link key={release.id} to={`/projects/${release.project_id}/releases/${release.id}`} className={row + ' hover:bg-surface-raised'}>{content}</Link>
            : <div key={release.id} className={row}>{content}</div>
        })}</div> : <EmptyState icon={Boxes} title="No releases yet" action={<Link to="/applications?deploy=true" className="inline-flex min-h-9 items-center text-sm font-semibold text-accent">Deploy an application</Link>} />}
      </Card>
      <div className="min-w-0 space-y-4">
        <section aria-labelledby="overview-projects" className="space-y-3">
          <div className="flex items-center justify-between gap-3">
            <h2 id="overview-projects" className="text-lg font-semibold">Projects</h2>
            <Link to="/projects" className="inline-flex min-h-9 items-center gap-2 text-sm font-semibold text-accent">View projects <ArrowRight className="size-4" aria-hidden="true" /></Link>
          </div>
          {projects.length > 0 ? <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-1">
            {projects.slice(0, 6).map((project) => <ProjectGroupCard key={project.id} project={project} />)}
          </div> : <p className="text-sm text-muted">{counts.projects > 0 ? 'Open Projects to see your ungrouped sources.' : 'No projects yet.'}</p>}
        </section>
        {!publicDemo && <Card>
          <div className="flex flex-wrap items-center justify-between gap-3"><h2 className="font-semibold">Control plane</h2><Status value={demoMode ? 'simulated' : diagnostics.isPending ? 'pending' : diagnostics.data?.ready ? 'ready' : 'manual_action_required'} /></div>
          <Link to="/settings" className="mt-3 inline-flex min-h-9 items-center gap-2 text-sm font-semibold text-accent">Readiness and recovery <ArrowRight className="size-4" aria-hidden="true" /></Link>
          {demoMode && <DemoControls />}
        </Card>}
      </div>
    </div>

    {publicDemo && <details className="rounded-[var(--radius-lg)] border bg-surface">
      <summary className="min-h-11 cursor-pointer rounded-[var(--radius-lg)] px-4 py-3 text-sm font-semibold hover:bg-surface-raised">Guided walkthroughs</summary>
      <div className="grid gap-4 border-t p-4 xl:grid-cols-[minmax(0,1.6fr)_minmax(16rem,1fr)]">
        <div className="console-feature grid overflow-hidden rounded-[var(--radius-md)] border">
          <div className="grid items-center gap-8 p-5 sm:p-7">
            <div>
              <h2 className="max-w-[18ch] text-balance text-3xl font-semibold tracking-tight sm:text-4xl">From pull request to HTTPS preview</h2>
              <p className="mt-3 max-w-[46ch] text-sm leading-6 text-muted">Review a commit, give it an isolated Kubernetes namespace, and remove the preview when the PR closes.</p>
              <Link to="/demo/preview" className="mt-5 inline-flex min-h-11 items-center gap-2 rounded-[var(--radius-sm)] bg-accent px-4 text-sm font-semibold text-accent-ink hover:bg-accent-strong">Try the preview walkthrough <ArrowRight className="size-4 shrink-0" aria-hidden="true" /></Link>
            </div>
            <ol className="console-demo-flow grid grid-cols-3 gap-3" aria-label="Preview workflow">
              {[[GitPullRequest, 'Review commit', 'GitHub'], [Boxes, 'Isolate workload', 'Kubernetes'], [LockKeyhole, 'Share preview', 'HTTPS']].map(([Icon, title, detail]) => <li key={title} className="relative min-w-0">
                <div className="console-flow-icon grid size-11 place-items-center rounded-lg border bg-surface text-accent"><Icon className="size-5" aria-hidden="true" /></div>
                <p className="mt-3 text-xs font-semibold sm:text-sm">{title}</p>
                <p className="mt-1 text-xs text-muted">{detail}</p>
              </li>)}
            </ol>
          </div>
          <Link to="/sample-deployment" aria-label="Try a sample app" className="flex min-h-12 flex-wrap items-center justify-between gap-2 border-t bg-surface/75 px-5 py-3 text-sm hover:bg-surface-raised sm:px-7">
            <span className="inline-flex items-center gap-2 text-muted"><Play className="size-4 text-accent" aria-hidden="true" /> Simulate a Docker rollout</span>
            <span className="inline-flex items-center gap-2 font-semibold text-accent">Try a sample app <ArrowRight className="size-4" aria-hidden="true" /></span>
          </Link>
        </div>
        <PublicReleaseSimulator status={previewStatus} onChange={setPreviewStatus} />
      </div>
    </details>}
  </div>
}

const sampleOutcomes = {
  ready: { label: 'Candidate ready', detail: 'The sample image built successfully and passed readiness checks.' },
  active: { label: 'Candidate promoted', detail: 'The sample route now points to the new release.' },
  failed: { label: 'Build failed', detail: 'Dependency installation failed. The previous sample release is still serving traffic.' },
}

function PublicReleaseSimulator({ status, onChange }) {
  const outcome = sampleOutcomes[status]
  const progress = { ready: 1, active: 2, failed: 0 }[status]
  return <section aria-labelledby="demo-scenario" className="grid content-start gap-3 rounded-[var(--radius-md)] border p-4">
    <h3 id="demo-scenario" className="text-sm font-semibold">Release simulator</h3>
    <ol className="grid grid-cols-3 gap-2" aria-label="Release progress">
      {['Build', 'Readiness', 'Traffic'].map((label, index) => <li key={label} aria-current={progress === index ? 'step' : undefined} className="grid gap-2 text-xs">
        <span className="h-1 overflow-hidden rounded-full bg-surface-inset" aria-hidden="true">
          <span key={index <= progress ? status : label} className={index > progress ? 'hidden' : `console-meter block h-full rounded-full ${status === 'failed' ? 'bg-danger' : 'bg-accent'}`} />
        </span>
        {label}
      </li>)}
    </ol>
    <div role="status" className="rounded-[var(--radius-sm)] border bg-surface-inset p-3">
      <div key={status} className="signal-in">
        <p className="text-sm font-semibold">{outcome.label}</p>
        <p className="mt-1 text-xs leading-5 text-muted">{outcome.detail}</p>
      </div>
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
  return <Link to={to} className="group grid min-w-0 gap-2 bg-surface px-4 py-4 transition-colors hover:bg-surface-raised focus-visible:-outline-offset-2">
    <span className="flex items-center justify-between gap-2">
      <Icon className={`size-4 ${danger ? 'text-danger' : 'text-accent'}`} aria-hidden="true" />
      <ArrowRight className="size-3.5 text-muted transition-transform motion-safe:group-hover:translate-x-0.5" aria-hidden="true" />
    </span>
    <span className="text-3xl font-semibold tracking-tight tabular-nums">{value}</span>
    <span className="text-xs text-muted">{label}</span>
  </Link>
}
