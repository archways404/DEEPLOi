import { useQuery } from '@tanstack/react-query'
import { api } from '../lib/api'
import { Button, Dialog, ErrorState } from './ui'

const notes = {
  pending: 'Waiting for GitHub approval.',
  connected: 'GitHub account connected.',
  denied: 'GitHub authorization was declined.',
  expired: 'This code has expired. Close this dialog and request a new one.',
  failed: 'GitHub could not authorize this code. Close this dialog and try again.',
}

export function GitHubDeviceDialog({ flow, onClose }) {
  const update = useQuery({
    queryKey: ['github-device', flow.id],
    queryFn: () => api(`/integrations/github/device/${flow.id}`, { method: 'POST' }),
    retry: false,
    refetchOnWindowFocus: false,
    refetchOnReconnect: false,
    refetchInterval: (query) => query.state.data?.status === 'pending'
      ? query.state.data.retry_after * 1000 : false,
    gcTime: 0,
  })
  const status = update.data?.status ?? 'pending'
  const pending = status === 'pending'
  return <Dialog
    open
    title="Connect GitHub with a code"
    description="Open GitHub and enter the code shown here to authorize this DEEPLOi instance."
    onClose={onClose}
    actions={<Button variant="secondary" onClick={onClose}>{pending ? 'Cancel' : 'Done'}</Button>}
  >
    {pending && <>
      <p className="mb-3 select-all font-mono text-lg font-semibold">{flow.user_code}</p>
      <a className="inline-flex min-h-10 items-center text-accent-strong underline"
        href="https://github.com/login/device" target="_blank" rel="noreferrer">Open GitHub in a new tab</a>
    </>}
    {update.error
      ? <ErrorState error={update.error} retry={update.refetch} />
      : <p className="mt-3 text-sm text-muted" role="status">{notes[status]}</p>}
  </Dialog>
}
