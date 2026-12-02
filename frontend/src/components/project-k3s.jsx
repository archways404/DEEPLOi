import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '../lib/api'
import { Button, Card, ErrorState, LoadingState, Status } from './ui'

export function ProjectK3s({ groupId }) {
  const client = useQueryClient()
  const path = `/project-groups/${encodeURIComponent(groupId)}/bundled-k3s`
  const queryKey = ['project-k3s', groupId]
  const refresh = () => client.invalidateQueries({ queryKey })
  const query = useQuery({
    queryKey,
    queryFn: () => api(path),
    refetchInterval: (query) => query.state.data?.runtime.requested ? 2500 : false,
  })
  const change = useMutation({
    mutationFn: (state) => api(path, { method: 'PUT', body: { state } }),
    onSuccess: refresh,
  })
  const connect = useMutation({
    mutationFn: async () => {
      const result = await api(`${path}/connect`, { method: 'POST' })
      if (!result.reachable) throw new Error(result.detail || 'The cluster API is unavailable.')
    },
    onSettled: async () => {
      await Promise.all([refresh(), client.invalidateQueries({ queryKey: ['clusters'] })])
    },
  })

  const { runtime, credentials_ready: ready, connection_status: connection } = query.data ?? {}
  const running = runtime?.state === 'running'
  const requested = runtime?.requested
  const created = Boolean(requested)
  const stopping = running && requested === 'stopped'
  const starting = requested === 'running' && (runtime.state === 'provisioning' || (running && !ready))
  const status = stopping ? 'stopping' : starting ? 'provisioning' : runtime?.state
  const action = running ? 'Stop cluster' : created ? 'Start cluster' : 'Create k3s cluster'
  const error = change.error || connect.error

  return <Card aria-labelledby="project-k3s-title" className="space-y-3 p-4">
    <div className="flex flex-wrap items-start justify-between gap-3">
      <div className="min-w-0">
        <h2 id="project-k3s-title" className="text-lg font-semibold">Dedicated k3s cluster</h2>
        <p className="mt-1 text-sm text-muted">Run this project’s Kubernetes workloads on a single-node cluster with its own data and credentials.</p>
      </div>
      <div role="status">{created && <Status value={status} />}</div>
    </div>
    {query.isLoading && <LoadingState label="Checking project k3s" />}
    {query.error && <ErrorState error={query.error} retry={query.refetch} />}
    {runtime && !query.error && <>
      <div className="flex flex-wrap gap-2">
        <Button variant="secondary" loading={change.isPending} disabled={connect.isPending || stopping}
          onClick={() => { connect.reset(); change.mutate(running ? 'stopped' : 'running') }}>
          {stopping ? 'Stopping cluster' : action}
        </Button>
        {running && ready && requested === 'running' &&
          <Button loading={connect.isPending} disabled={change.isPending}
            onClick={() => { change.reset(); connect.mutate() }}>{connection === 'connected' ? 'Reconnect cluster' : 'Connect cluster'}</Button>}
      </div>
      <div role="status">
        {running && ready && connection === 'connected' &&
          <p className="text-sm text-muted">Connected. Choose this cluster when configuring a Kubernetes environment. The <code>deplj-project</code> namespace is ready to use.</p>}
      </div>
      {created && <p className="text-xs text-muted">Stopping the cluster interrupts its workloads and keeps its data.</p>}
    </>}
    {error && <ErrorState error={error} />}
  </Card>
}
