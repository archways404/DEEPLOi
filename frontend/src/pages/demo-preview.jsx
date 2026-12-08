import { useState } from 'react'
import { ArrowLeft, ArrowRight, CheckCircle2, GitPullRequest, Globe, Layers3, LockKeyhole, RotateCcw } from 'lucide-react'
import { Link, Navigate } from 'react-router'
import { useAuth } from '../app/providers'
import { Button, Card, Status } from '../components/ui'

const commit = 'e8269d27893977c5cb7c75d927d73073699e706a'
const namespace = 'deplj-pr-launchpad-42'
const previewUrl = `https://${namespace}.preview.example.test`
const stages = [
  { icon: GitPullRequest, short: 'Review', title: 'Review the commit', action: 'Apply reviewed commit', detail: 'DEEPLOi pins the PR head and prepares an isolated Kubernetes namespace.' },
  { icon: Layers3, short: 'Provision', title: 'Wait for readiness', action: 'Simulate readiness', detail: 'The workload and TLS certificate must both be Ready before DEEPLOi shows the URL.' },
  { icon: Globe, short: 'Preview', title: 'Share the preview', action: 'Close pull request', detail: 'The HTTPS preview is ready to share. Close the PR to see what DEEPLOi removes.' },
  { icon: RotateCcw, short: 'Cleanup', title: 'Preview cleaned up', action: 'Run walkthrough again', detail: 'The namespace, workload, route, and certificate have been removed.' },
]

export function DemoPreviewPage() {
  const { bootstrap } = useAuth()
  const [step, setStep] = useState(0)
  if (!bootstrap?.public_demo) return <Navigate to="/dashboard" replace />
  const current = stages[step]
  const visible = step === 1 || step === 2
  const ready = step === 2

  return <div className="mx-auto max-w-6xl space-y-6">
    <Link to="/dashboard" className="inline-flex min-h-10 items-center gap-2 text-sm text-muted hover:text-foreground">
      <ArrowLeft className="size-4" aria-hidden="true" /> Overview
    </Link>
    <header className="space-y-2">
      <h1 className="text-balance text-4xl font-semibold">Kubernetes PR preview</h1>
      <p className="text-pretty text-sm text-muted">Walk through review, HTTPS readiness, and cleanup. This demo runs in your browser.</p>
    </header>
    <Card className="console-feature overflow-hidden p-0">
      <div className="flex flex-wrap items-start justify-between gap-4 p-5 sm:px-7">
        <div>
          <p className="flex items-center gap-2 font-mono text-xs font-medium text-accent"><GitPullRequest className="size-4" aria-hidden="true" /> launchpad/web #42</p>
          <h2 className="mt-2 text-balance text-2xl font-semibold tracking-tight">Update the welcome page</h2>
        </div>
        <Status value={step === 3 ? 'closed' : 'open'} />
      </div>
      <dl className="grid gap-px border-t bg-border sm:grid-cols-2">
        <div className="min-w-0 bg-surface px-5 py-3 sm:px-7"><dt className="text-xs text-muted">Reviewed commit</dt><dd className="mt-1 break-all font-mono text-xs">{commit}</dd></div>
        <div className="min-w-0 bg-surface px-5 py-3 sm:px-7"><dt className="text-xs text-muted">Preview namespace</dt><dd className="mt-1 break-all font-mono text-xs">{namespace}</dd></div>
      </dl>
    </Card>
    <div className="grid items-start gap-4 xl:grid-cols-[minmax(0,1.1fr)_minmax(0,1fr)]">
      <Card className="space-y-5">
        <ol className="grid grid-cols-2 gap-3 sm:grid-cols-4" aria-label="Preview lifecycle">
          {stages.map(({ short, icon: Icon }, index) => <li key={short} aria-current={step === index ? 'step' : undefined}
            className="grid gap-2 text-xs font-medium text-muted aria-[current=step]:text-accent">
            <span className="h-1 overflow-hidden rounded-full bg-surface-inset" aria-hidden="true">
              {index <= step && <span className={index === step ? 'console-meter block h-full rounded-full bg-accent' : 'block h-full rounded-full bg-success'} />}
            </span>
            <span className="flex items-center gap-1.5">
              {step > index ? <CheckCircle2 className="size-4 shrink-0 text-success" aria-hidden="true" /> : <Icon className="size-4 shrink-0" aria-hidden="true" />}
              {short}
            </span>
          </li>)}
        </ol>
        <div role="status" className="rounded-lg border bg-surface-inset p-4">
          <div key={step} className="signal-in">
            <h2 className="text-balance text-xl font-semibold">{current.title}</h2>
            <p className="mt-1 text-pretty text-sm leading-6 text-muted">{current.detail}</p>
          </div>
        </div>
        <Button onClick={() => setStep(step === 3 ? 0 : step + 1)}>
          {current.action}{step === 3 ? <RotateCcw className="size-4" aria-hidden="true" /> : <ArrowRight className="size-4" aria-hidden="true" />}
        </Button>
      </Card>
      <Card className="space-y-3">
        <h2 className="text-balance text-lg font-semibold">Preview resources</h2>
        <ul className="divide-y">
          {[[Layers3, 'Namespace and workload'], [Globe, 'Ingress'], [LockKeyhole, 'TLS certificate']].map(([Icon, label]) => <li key={label} className="flex flex-wrap items-center justify-between gap-2 py-2.5 text-sm">
            <span className="inline-flex items-center gap-2"><Icon className="size-4 text-muted" aria-hidden="true" />{label}</span>
            <Status key={step} className="signal-in" value={ready ? 'ready' : visible ? 'pending' : step === 3 ? 'removed' : 'planned'} />
          </li>)}
        </ul>
        {ready && <div className="signal-in space-y-2 rounded-md border border-success/30 bg-success-soft p-3">
          <p className="text-xs font-semibold text-success">Simulated HTTPS URL</p>
          <code className="block break-all text-xs">{previewUrl}</code>
          <details className="text-sm"><summary className="min-h-8 cursor-pointer font-semibold">Open simulated preview</summary><div className="mt-2 rounded-md border bg-surface p-3"><p className="font-mono text-xs font-semibold text-success">HTTP 200</p><p className="mt-1 font-semibold">Welcome to Launchpad</p><p className="mt-1 text-xs text-muted">The sample workload served this response.</p></div></details>
        </div>}
      </Card>
    </div>
  </div>
}
