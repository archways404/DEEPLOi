import { useState } from 'react'
import { ArrowLeft, ArrowRight, CheckCircle2, GitPullRequest, Globe, Layers3, LockKeyhole, RotateCcw } from 'lucide-react'
import { Link, Navigate } from 'react-router'
import { useAuth } from '../app/providers'
import { Button, Card, Status } from '../components/ui'

const commit = 'e8269d27893977c5cb7c75d927d73073699e706a'
const namespace = 'deplj-pr-launchpad-42'
const previewUrl = `https://${namespace}.preview.example.test`
const stages = [
  { title: 'Review the commit', action: 'Apply reviewed commit', detail: 'DEEPLOi pins the PR head and prepares an isolated Kubernetes namespace.' },
  { title: 'Wait for readiness', action: 'Simulate readiness', detail: 'The workload and TLS certificate must both be Ready before DEEPLOi shows the URL.' },
  { title: 'Share the preview', action: 'Close pull request', detail: 'The HTTPS preview is ready to share. Close the PR to see what DEEPLOi removes.' },
  { title: 'Preview cleaned up', action: 'Run walkthrough again', detail: 'The namespace, workload, route, and certificate have been removed.' },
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
    <Card className="space-y-5">
      <div className="flex flex-wrap items-start justify-between gap-4">
        <div>
          <p className="flex items-center gap-2 text-sm text-muted"><GitPullRequest className="size-4 text-accent" aria-hidden="true" /> launchpad/web #42</p>
          <h2 className="mt-2 text-balance text-xl font-semibold">Update the welcome page</h2>
        </div>
        <Status value={step === 3 ? 'closed' : 'open'} />
      </div>
      <dl className="grid gap-3 sm:grid-cols-2">
        <div className="min-w-0 rounded-md border bg-surface-inset p-3"><dt className="text-xs text-muted">Reviewed commit</dt><dd className="mt-1 break-all font-mono text-xs">{commit}</dd></div>
        <div className="min-w-0 rounded-md border bg-surface-inset p-3"><dt className="text-xs text-muted">Preview namespace</dt><dd className="mt-1 break-all font-mono text-xs">{namespace}</dd></div>
      </dl>
    </Card>
    <div className="grid items-start gap-4 lg:grid-cols-[minmax(0,1.3fr)_minmax(0,1fr)]">
      <Card className="space-y-5">
        <ol className="grid gap-2 sm:grid-cols-2" aria-label="Preview lifecycle">
          {stages.map(({ title }, index) => <li key={title} aria-current={step === index ? 'step' : undefined}
            className="flex min-h-10 items-center gap-2 rounded-md border px-3 py-2 text-sm aria-[current=step]:border-accent aria-[current=step]:bg-accent-soft">
            {step > index && <CheckCircle2 className="size-4 shrink-0 text-success" aria-hidden="true" />}{title}
          </li>)}
        </ol>
        <div role="status" className="space-y-1">
          <h2 className="text-balance text-lg font-semibold">{current.title}</h2>
          <p className="text-pretty text-sm leading-6 text-muted">{current.detail}</p>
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
            <Status value={ready ? 'ready' : visible ? 'pending' : step === 3 ? 'removed' : 'planned'} />
          </li>)}
        </ul>
        {ready && <div className="space-y-2 rounded-md border border-success/30 bg-success-soft p-3">
          <p className="text-xs font-semibold text-success">Simulated HTTPS URL</p>
          <code className="block break-all text-xs">{previewUrl}</code>
          <details className="text-sm"><summary className="min-h-8 cursor-pointer font-semibold">Open simulated preview</summary><p className="pt-1 text-muted">Launchpad welcome page served successfully.</p></details>
        </div>}
      </Card>
    </div>
  </div>
}
