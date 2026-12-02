import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '../lib/api'
import { Button, Card, ErrorState, LoadingState, Status } from './ui'

const names = { docker: 'Local Docker Engine', k3s: 'Local k3s' }

export function BundledRuntimes({ clusters }) {
  const client = useQueryClient()
  const runtimes = useQuery({ queryKey: ['bundled-runtimes'], queryFn: () => api('/bundled-runtimes'), refetchInterval: 2_000 })
  const request = useMutation({
    mutationFn: ({ runtime, state }) => api(`/bundled-runtimes/${runtime}`, { method: 'PUT', body: { state } }),
    onSuccess: () => client.invalidateQueries({ queryKey: ['bundled-runtimes'] }),
  })
  const connect = useMutation({
    mutationFn: async () => {
      const result = await api('/bundled-runtimes/k3s/connect', { method: 'POST' })
      if (!result.reachable) throw new Error('k3s is starting. Try connecting again in a moment.')
    },
    onSettled: () => client.invalidateQueries({ queryKey: ['clusters'] }),
  })
  const connected = clusters.some(({ id, status }) => id === 'bundled-local-k3s' && status === 'connected')
  return <section aria-labelledby="bundled-runtime-title">
    <Card>
      <h2 id="bundled-runtime-title" className="text-xl font-semibold">Bundled runtimes</h2>
      <p className="mt-1 text-sm text-muted">Stopping a runtime interrupts its workloads. The stack keeps their data volumes.</p>
      {runtimes.isLoading ? <LoadingState label="Checking bundled runtimes" />
        : runtimes.error ? <ErrorState error={runtimes.error} retry={runtimes.refetch} />
          : <ul className="mt-4 divide-y rounded-[var(--radius-sm)] border">
            {runtimes.data.items.map(({ runtime, state, requested }) => {
              const changing = requested && requested !== state && !['failed', 'unavailable'].includes(state)
              const next = changing || (state === 'failed' && requested) ? requested : state === 'running' ? 'stopped' : 'running'
              const label = next === 'running' ? 'Start' : 'Stop'
              return <li key={runtime} className="flex flex-wrap items-center justify-between gap-3 p-3">
                <div className="flex flex-wrap items-center gap-2"><h3 className="text-sm font-semibold">{names[runtime]}</h3><Status value={changing ? (next === 'running' ? 'Starting' : 'Stopping') : state} /></div>
                <div className="flex flex-wrap gap-2">
                  {runtime === 'k3s' && state === 'running' && !changing && <Button size="sm" variant={connected ? 'secondary' : 'primary'} loading={connect.isPending} onClick={() => connect.mutate()}>{connected ? 'Reconnect bundled k3s' : 'Connect bundled k3s'}</Button>}
                  <Button size="sm" variant="secondary" disabled={state === 'unavailable' || Boolean(changing) || connect.isPending} loading={request.isPending} onClick={() => request.mutate({ runtime, state: next })}>{label}<span className="sr-only"> {names[runtime]}</span></Button>
                </div>
              </li>
            })}
          </ul>}
      {(request.error || connect.error) && <div className="mt-3"><ErrorState error={request.error || connect.error} /></div>}
    </Card>
  </section>
}
