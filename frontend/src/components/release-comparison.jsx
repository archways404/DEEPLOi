import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { api } from '../lib/api'
import { ErrorState } from './ui'
import { titleCase } from '../lib/utils'

export function ReleaseComparison({ id, kubernetes = false }) {
  const [open, setOpen] = useState(false)
  const kind = kubernetes ? 'kubernetes-deployment-requests' : 'releases'
  const comparison = useQuery({
    enabled: open,
    queryKey: ['release-comparison', kind, id],
    queryFn: ({ signal }) => api(`/${kind}/${encodeURIComponent(id)}/comparison`, { signal }),
    staleTime: 0,
    retry: false,
  })
  const data = comparison.data
  return <details className="min-w-0 rounded-[var(--radius-sm)] border bg-surface-inset text-sm"
    onToggle={(event) => setOpen(event.currentTarget.open)}>
    <summary className="min-h-10 cursor-pointer px-3 py-2.5 font-semibold">
      {kubernetes ? 'Compare with last healthy revision' : 'Compare with active release'}
    </summary>
    {open && <div className="grid gap-3 border-t px-3 py-3">
      {comparison.isPending && <p role="status" className="text-muted">Loading comparison…</p>}
      {comparison.error && <ErrorState error={comparison.error} retry={comparison.refetch} />}
      {data && !comparison.error && <>
        <dl className="grid min-w-0 gap-2 sm:grid-cols-2">
          <div className="min-w-0"><dt className="text-xs text-muted">Baseline</dt><dd className="mt-1 break-all font-mono text-xs">{data.baseline_revision || 'No previous deployment'}</dd></div>
          <div className="min-w-0"><dt className="text-xs text-muted">Candidate</dt><dd className="mt-1 break-all font-mono text-xs">{data.candidate_revision}</dd></div>
        </dl>
        {kubernetes ? <ComponentChanges data={data} /> : <VariableChanges data={data} />}
      </>}
    </div>}
  </details>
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
