import { useEffect, useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '../lib/api'
import { ProjectK3sBackups } from './project-k3s-backups'
import { Button, Card, Dialog, ErrorState, LoadingState, Status } from './ui'
import { ProjectK3sNamespace } from './project-k3s-namespace'
import { ProjectK3sUpgrade } from './project-k3s-upgrade'

export function ProjectK3s({ groupId }) {
  const client = useQueryClient()
  const path = `/project-groups/${encodeURIComponent(groupId)}/bundled-k3s`
  const queryKey = ['project-k3s', groupId]
  const [confirmDelete, setConfirmDelete] = useState(false)
  const refresh = () => client.invalidateQueries({ queryKey })
  const refreshClusters = () => Promise.all([refresh(), client.invalidateQueries({ queryKey: ['clusters'] })])
  const query = useQuery({
    queryKey,
    queryFn: () => api(path),
    refetchInterval: (query) => query.state.data?.runtime.requested ? 2500 : false,
  })
  const backupsPath = `${path}/backups`
  const backupKey = [...queryKey, 'backups']
  const backups = useQuery({
    queryKey: backupKey,
    queryFn: () => api(backupsPath),
    refetchInterval: (query) => query.state.data?.busy ? 2000 : 15000,
  })
  const backupBusy = Boolean(backups.data?.busy)
  const backupOperationId = backups.data?.operation?.id
  useEffect(() => {
    if (backupOperationId && !backupBusy) {
      void client.invalidateQueries({ queryKey: ['project-k3s', groupId], exact: true })
    }
  }, [backupOperationId, backupBusy, client, groupId])
  const change = useMutation({
    mutationFn: (state) => api(path, { method: 'PUT', body: { state } }),
    onSuccess: refresh,
  })
  const connect = useMutation({
    mutationFn: async () => {
      const result = await api(`${path}/connect`, { method: 'POST' })
      if (!result.reachable) throw new Error(result.detail || 'The cluster API is unavailable.')
    },
    onSettled: refreshClusters,
  })
  const remove = useMutation({
    mutationFn: () => api(path, { method: 'DELETE' }),
    onSuccess: async () => {
      await refreshClusters()
      setConfirmDelete(false)
    },
  })

  const { runtime, credentials_ready: ready, connection_status: connection } = query.data ?? {}
  const running = runtime?.state === 'running'
  const requested = runtime?.requested
  const created = Boolean(requested || connection)
  const deleting = requested === 'deleted'
  const deleteFailed = deleting && runtime.state === 'delete_failed'
  const stopping = running && requested === 'stopped'
  const starting = requested === 'running' && (runtime.state === 'provisioning' || (running && !ready))
  const status = deleting && !deleteFailed ? 'deleting' : stopping ? 'stopping' : starting ? 'provisioning' : runtime?.state
  const action = running ? 'Stop cluster' : created ? 'Start cluster' : 'Create k3s cluster'
  const error = change.error || connect.error

  function closeDelete() {
    if (remove.isPending) return
    setConfirmDelete(false)
    remove.reset()
  }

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
      {!deleting && <div className="flex flex-wrap gap-2">
        <Button variant="secondary" loading={change.isPending} disabled={connect.isPending || stopping || backupBusy}
          onClick={() => { connect.reset(); change.mutate(running ? 'stopped' : 'running') }}>
          {stopping ? 'Stopping cluster' : action}
        </Button>
        {running && ready && requested === 'running' &&
          <Button loading={connect.isPending} disabled={change.isPending || backupBusy}
            onClick={() => { change.reset(); connect.mutate() }}>{connection === 'connected' ? 'Reconnect cluster' : 'Connect cluster'}</Button>}
        {created && <Button variant="danger" disabled={change.isPending || connect.isPending || backupBusy}
          onClick={() => setConfirmDelete(true)}>Delete cluster</Button>}
        {running && ready && requested === 'running' && connection === 'connected' && <ProjectK3sNamespace path={path} />}
      </div>}
      {deleteFailed && <p role="status" className="text-sm text-danger">The controller could not finish deleting the cluster. It will retry automatically.</p>}
      <div role="status">
        {!deleting && running && ready && connection === 'connected' &&
          <p className="text-sm text-muted">Connected. Choose this cluster when configuring a Kubernetes environment. The <code>deplj-project</code> namespace is ready to use.</p>}
      </div>
      {created && !deleting && <p className="text-xs text-muted">Stopping the cluster interrupts its workloads and keeps its data.</p>}
    </>}
    {error && !deleting && <ErrorState error={error} />}
    {created && !deleting && <ProjectK3sUpgrade path={path} data={backups.data}
      running={running && requested === 'running'} disabled={!requested || stopping || backupBusy || change.isPending || connect.isPending || remove.isPending}
      onChange={() => Promise.all([refresh(), client.invalidateQueries({ queryKey: backupKey })])} />}
    {!deleting && <ProjectK3sBackups path={backupsPath} data={backups.data} error={backups.error}
      created={created} lifecycleBusy={change.isPending || connect.isPending || remove.isPending || stopping}
      onChange={() => Promise.all([refresh(), client.invalidateQueries({ queryKey: backupKey })])} />}
    <Dialog open={confirmDelete} onClose={closeDelete} title="Delete dedicated k3s cluster?"
      description="This permanently deletes the cluster’s workloads, credentials, and data. Reassign every environment using it before deleting."
      destructive actions={<>
        <Button variant="secondary" disabled={remove.isPending} onClick={closeDelete}>Cancel</Button>
        <Button variant="danger" loading={remove.isPending} onClick={() => remove.mutate()}>Delete cluster</Button>
      </>}>
      <p className="text-sm text-muted">The project and its repositories stay in DEEPLOi.</p>
      {remove.error && <div className="mt-3"><ErrorState error={remove.error} /></div>}
    </Dialog>
  </Card>
}
