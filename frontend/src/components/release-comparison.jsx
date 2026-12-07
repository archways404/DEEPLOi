import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { api } from '../lib/api'
import { ErrorState, Status } from './ui'
import { titleCase } from '../lib/utils'

export function ReleaseComparison({ id, kubernetes = false, expanded = false, approval }) {
  const [open, setOpen] = useState(expanded)
  const kind = kubernetes ? 'kubernetes-deployment-requests' : 'releases'
  const comparison = useQuery({
    enabled: open,
    queryKey: ['release-comparison', kind, id],
    queryFn: ({ signal }) => api(`/${kind}/${encodeURIComponent(id)}/comparison`, { signal }),
    staleTime: 0,
    retry: false,
  })
  const data = comparison.data
  return <details open={open} className="min-w-0 rounded-[var(--radius-sm)] border bg-surface-inset text-sm"
    onToggle={(event) => setOpen(event.currentTarget.open)}>
    <summary className="min-h-10 cursor-pointer px-3 py-2.5 font-semibold">
      {kubernetes ? 'Compare with last healthy revision' : 'Compare with active release'}
    </summary>
    {open && <div className="grid gap-3 border-t px-3 py-3">
      {comparison.isPending && <p role="status" className="text-muted">Loading comparison…</p>}
      {comparison.error && <ErrorState error={comparison.error} retry={comparison.refetch} />}
      {data && !comparison.error && <>
        {approval && <p className="text-sm font-medium">{approval}</p>}
        <div className="grid min-w-0 gap-3 sm:grid-cols-2">
          <ReleaseSide title="Running" record={data.running} revision={data.baseline_revision} />
          <ReleaseSide title="Candidate" record={data.candidate} revision={data.candidate_revision} />
        </div>
        {kubernetes ? <ComponentChanges data={data} /> : <>
          <VariableChanges data={data} />
          <RouteChanges routes={data.routes || []} />
        </>}
      </>}
    </div>}
  </details>
}

function ReleaseSide({ title, record, revision }) {
  return <section aria-label={title} className="min-w-0 space-y-3 rounded-md border bg-surface p-3">
    <h3 className="text-balance font-semibold">{title}</h3>
    {revision ? <dl className="space-y-2 text-xs">
      <div><dt className="text-muted">Revision</dt><dd className="break-all font-mono">{revision}</dd></div>
      {record?.images.length > 0 && <div><dt className="text-muted">Image digest</dt><dd><ul className="space-y-1">
        {record.images.map(({ service, digest }) => <li key={service} className="min-w-0">
          <span className="mr-2">{service}</span><code className="break-all">{digest || 'Unavailable'}</code>
        </li>)}
      </ul></dd></div>}
      {record && <div><dt className="text-muted">Readiness</dt><dd>
        {record.readiness.length ? <ul className="space-y-1">{record.readiness.map(({ target, status, status_code }, index) => <li key={index} className="flex flex-wrap items-center gap-2">
          <Status value={status} /><span className="min-w-0 break-all font-mono">{target || 'Readiness check'}{status_code == null ? '' : ` (HTTP ${status_code})`}</span>
        </li>)}</ul> : <span className="text-muted">No recorded check</span>}
      </dd></div>}
    </dl> : <p className="text-xs text-muted">No previous deployment</p>}
  </section>
}

function RouteChanges({ routes }) {
  return <section className="space-y-2">
    <h3 className="text-balance font-semibold">Route targets</h3>
    {routes.length ? <ul className="divide-y rounded border">{routes.map((route) => <li key={JSON.stringify([route.domain, route.path])} className="space-y-1 p-3">
      <p className="break-all font-mono text-xs">{route.domain}{route.path}</p>
      <dl className="grid gap-1 text-xs sm:grid-cols-2">
        <div><dt className="text-muted">Running</dt><dd className="break-all font-mono">{route.running || 'No assigned target'}</dd></div>
        <div><dt className="text-muted">Candidate</dt><dd className="break-all font-mono">{route.candidate || 'No matching target'}</dd></div>
      </dl>
      {route.protected && <p className="text-xs text-warning">Protected route requires a verified access workflow.</p>}
    </li>)}</ul> : <p className="text-muted">No managed routes in this environment.</p>}
  </section>
}

function VariableChanges({ data }) {
  return <div className="grid gap-2">
    {data.source_changed && <p className="text-xs text-muted">Source configuration changed.</p>}
    <h3 className="font-semibold">Variable changes</h3>
    {data.variable_changes == null ? <p className="text-muted">Variable history is unavailable for one of these releases.</p>
      : data.variable_changes.length === 0 ? <p className="text-muted">No saved variable bindings changed.</p>
        : <ul className="divide-y rounded border">
          {data.variable_changes.map(({ name, kind }) => <li key={name} className="flex items-center justify-between gap-2 px-3 py-2">
            <code className="min-w-0 break-all text-xs">{name}</code><span className="text-xs text-muted">{titleCase(kind)}</span>
          </li>)}
        </ul>}
  </div>
}

function ComponentChanges({ data }) {
  return <div className="grid gap-2">
    {data.manifest_changed && <p className="text-xs text-muted">The rendered manifest changed.</p>}
    <h3 className="font-semibold">Component changes</h3>
    {data.component_changes == null ? <p className="text-muted">Component history is unavailable.</p>
      : data.component_changes.length === 0 ? <p className="text-muted">No image, replica, scaling, or resource changes were found.</p>
        : <ul className="space-y-2">
          {data.component_changes.map(({ name, kind, before, after }) => <li key={name} className="rounded border p-3">
            <p className="mb-2 flex flex-wrap items-center justify-between gap-2 font-semibold"><span className="break-all">{name}</span><span className="text-xs text-muted">{titleCase(kind)}</span></p>
            <div className="grid gap-2 sm:grid-cols-2">
              <ComponentValues title="Before" value={before} /><ComponentValues title="Candidate" value={after} />
            </div>
          </li>)}
        </ul>}
  </div>
}

function ComponentValues({ title, value }) {
  if (!value) return <p className="text-xs text-muted">{title}: absent</p>
  const scaling = value.scaling
  return <div className="grid min-w-0 gap-1 text-xs">
    <p className="font-semibold">{title}</p>
    {value.image && <code className="break-all">{value.image}</code>}
    <p className="text-muted">{value.workload}, {scaling?.mode === 'automatic' ? `${scaling.min_replicas}–${scaling.max_replicas} replicas` : `${value.replicas} replicas`}</p>
    {scaling?.mode === 'automatic' && <p className="text-muted">
      {[scaling.cpu_utilization && `CPU target ${scaling.cpu_utilization}%`, scaling.memory_utilization && `memory target ${scaling.memory_utilization}%`].filter(Boolean).join(', ')}
    </p>}
    {value.resources && <p className="break-words text-muted">{Object.entries(value.resources).filter(([, values]) => values).map(([group, values]) =>
      `${titleCase(group)} ${Object.entries(values).filter(([, amount]) => amount != null).map(([resource, amount]) => `${resource} ${amount}`).join(', ')}`).join(' / ')}</p>}
  </div>
}
