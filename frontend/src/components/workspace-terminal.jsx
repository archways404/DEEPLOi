import { useRef, useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { ChevronDown, Maximize2, Minimize2 } from 'lucide-react'
import { queries } from '../lib/api'
import { releaseTerminalEntries } from '../lib/release-terminal'
import { terminalPanelId } from '../lib/terminal-panel'
import { Button, ErrorState, LoadingState } from './ui'
import { LiveTerminal } from './live-terminal'

const minHeight = 28
const maxHeight = 68
const defaultHeight = 42

export function WorkspaceTerminal({ open, onClose, source }) {
  const [height, setHeight] = useState(defaultHeight)
  const [expanded, setExpanded] = useState(false)
  const [runtimeFor, setRuntimeFor] = useState(null)
  const drag = useRef(null)
  const currentHeight = expanded ? maxHeight : height
  const showRuntime = !source || runtimeFor === source
  const runtime = useQuery({ queryKey: ['console', 'all'], queryFn: () => queries.console(), enabled: open && showRuntime })

  function resize(value) {
    setExpanded(false)
    setHeight(Math.min(maxHeight, Math.max(minHeight, Math.round(value))))
  }

  return <section id={terminalPanelId} hidden={!open} aria-label="Terminal panel" tabIndex={-1}
    className="min-w-0 shrink-0 border-t bg-surface pb-[env(safe-area-inset-bottom)] focus-visible:outline-offset-[-2px]"
    onKeyDown={(event) => {
      if (event.key === 'Escape' && !event.defaultPrevented) {
        event.preventDefault()
        onClose()
      }
    }}
    style={{ height: currentHeight + 'dvh' }}>
    {open && <div className="flex h-full min-h-0 flex-col">
      <div role="separator" aria-label="Resize terminal panel" aria-orientation="horizontal"
        aria-valuemin={minHeight} aria-valuemax={maxHeight} aria-valuenow={currentHeight}
        aria-valuetext={currentHeight + '% of window height'} aria-controls="terminal-panel-output"
        tabIndex={0} className="group flex h-6 shrink-0 sm:h-4 touch-none cursor-row-resize items-center justify-center hover:bg-surface-muted focus-visible:bg-surface-muted"
        onPointerDown={(event) => {
          if (event.button !== 0 || !event.isPrimary) return
          drag.current = { y: event.clientY, height: currentHeight }
          event.currentTarget.setPointerCapture(event.pointerId)
        }}
        onPointerMove={(event) => {
          if (drag.current && event.currentTarget.hasPointerCapture(event.pointerId)) {
            resize(drag.current.height + 100 * (drag.current.y - event.clientY) / window.innerHeight)
          }
        }}
        onLostPointerCapture={() => { drag.current = null }}
        onKeyDown={(event) => {
          const values = { ArrowUp: currentHeight + 5, ArrowDown: currentHeight - 5, Home: minHeight, End: maxHeight }
          if (!Object.hasOwn(values, event.key)) return
          event.preventDefault()
          resize(values[event.key])
        }}>
        <span className="h-1 w-8 rounded-full bg-border-strong group-hover:bg-muted" aria-hidden="true" />
      </div>
      <div className="flex min-w-0 shrink-0 items-center justify-between gap-1 border-b px-2 sm:px-4">
        <h2 className="shrink-0 text-sm font-semibold">Terminal</h2>
        <div className="ml-auto flex min-w-0 items-center gap-1">
          {source && <div role="group" aria-label="Terminal source" className="flex items-center gap-1">
            <Button type="button" variant={showRuntime ? 'secondary' : 'ghost'} size="sm" className="px-2"
              aria-pressed={showRuntime} onClick={() => setRuntimeFor(source)}>Runtime</Button>
            <Button type="button" variant={showRuntime ? 'ghost' : 'secondary'} size="sm" className="px-2"
              aria-pressed={!showRuntime} onClick={() => setRuntimeFor(null)}>Docked</Button>
          </div>}
          <Button variant="ghost" size="sm" className="min-h-8 w-8 p-0" type="button"
            aria-label={expanded ? 'Restore terminal height' : 'Expand terminal panel'}
            title={expanded ? 'Restore terminal height' : 'Expand terminal panel'} onClick={() => setExpanded(!expanded)}>
            {expanded ? <Minimize2 className="size-4" aria-hidden="true" /> : <Maximize2 className="size-4" aria-hidden="true" />}
          </Button>
          <Button variant="ghost" size="sm" className="min-h-8 w-8 p-0" type="button"
            aria-label="Collapse terminal panel" title="Collapse terminal panel" onClick={onClose}>
            <ChevronDown className="size-4" aria-hidden="true" />
          </Button>
        </div>
      </div>
      <div id="terminal-panel-output" className="min-h-0 flex-1 overflow-auto">
        {showRuntime ? (
          runtime.isPending ? <LoadingState label="Reading runtime output" />
            : runtime.error ? <ErrorState error={runtime.error} retry={runtime.refetch} />
              : <LiveTerminal key="all-runtimes" title="deplj.all-runtimes" initialEntries={runtime.data.items}
                streamUrl="/api/console/events?tail=500" docked />
          ) : source.deploymentId ? <DeploymentOutput key={source.deploymentId} id={source.deploymentId} />
            : source.pod ? <PodOutput key={JSON.stringify([source.pod.clusterId, source.pod.namespace, source.pod.name])} pod={source.pod} />
            : source.releaseOutput ? <DockedRelease key={source.title} source={source} />
          : <LiveTerminal key={source.streamUrl} {...source} docked />}
      </div>
    </div>}
  </section>
}

function DeploymentOutput({ id }) {
  const deployments = useQuery({ queryKey: ['deployments'], queryFn: queries.deployments })
  const logs = useQuery({ queryKey: ['deployment-logs', id], queryFn: () => queries.deploymentLogs(id, 500) })
  const deployment = deployments.data?.items.find((item) => item.id === id)
  if (logs.isPending) return <LoadingState label="Reading container logs" />
  if (logs.error) return <ErrorState error={logs.error} retry={logs.refetch} />
  return <LiveTerminal title={`${deployment?.project_name || 'deployment'}.${deployment?.environment_name || 'runtime'}`}
    initialEntries={logs.data?.items || [{ source: deployment?.project_name || 'runtime', available: true, logs: logs.data?.logs || '' }]}
    streamUrl={`/api/deployments/${encodeURIComponent(id)}/logs/events?tail=500`} docked />
}

function PodOutput({ pod }) {
  const { clusterId, namespace, name } = pod
  const logs = useQuery({
    queryKey: ['cluster-pod-logs', clusterId, namespace, name],
    queryFn: () => queries.clusterPodLogs(clusterId, namespace, name, 500),
  })
  if (logs.isPending) return <LoadingState label="Reading pod logs" />
  if (logs.error) return <ErrorState error={logs.error} retry={logs.refetch} />
  return <div className="flex h-full min-w-0 flex-col">
    <dl className="flex shrink-0 flex-wrap gap-x-4 gap-y-1 px-3 py-2 text-xs wrap-anywhere">
      <div><dt className="inline text-muted">Workload </dt><dd className="inline font-mono">{pod.workload_kind} / {pod.workload}</dd></div>
      <div><dt className="inline text-muted">Node </dt><dd className="inline font-mono">{logs.data.node || pod.node || 'Pending'}</dd></div>
      <div><dt className="inline text-muted">Containers </dt><dd className="inline font-mono">{logs.data.containers?.join(', ') || 'Unavailable'}</dd></div>
    </dl>
    <div className="min-h-0 flex-1">
      <LiveTerminal title={`kubernetes.${namespace}.${name}`} initialEntries={logs.data.items || []}
        streamUrl={`/api/clusters/${encodeURIComponent(clusterId)}/pods/${encodeURIComponent(namespace)}/${encodeURIComponent(name)}/logs/events?tail=500`}
        redactionNote="Known DEEPLOi secrets redacted before delivery; external values may still appear" docked />
    </div>
  </div>
}

function DockedRelease({ source }) {
  const { releaseId, stage } = source.releaseOutput
  const release = useQuery({ queryKey: ['release', releaseId], queryFn: () => queries.release(releaseId), refetchInterval: 2000 })
  if (release.error) return <ErrorState error={release.error} retry={release.refetch} />
  const entries = release.data ? releaseTerminalEntries(
    release.data.release, release.data.pipeline?.stages || [], release.data.job_events || [], stage,
  ) : source.initialEntries
  return <LiveTerminal title={source.title} initialEntries={entries} polling docked />
}
