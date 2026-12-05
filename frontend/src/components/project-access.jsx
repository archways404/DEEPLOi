import { useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Button, Card, Dialog, ErrorState, Input, LoadingState, SelectField } from './ui'
import { api } from '../lib/api'
import { formatTime } from '../lib/utils'

const roleOptions = [
  { value: 'viewer', label: 'Viewer' },
  { value: 'operator', label: 'Operator' },
  { value: 'admin', label: 'Project admin' },
]

export function ProjectAccess({ groupId, installationOwner }) {
  const grantRoles = installationOwner ? roleOptions : roleOptions.filter(({ value }) => value !== 'admin')
  const path = `/project-groups/${encodeURIComponent(groupId)}/access`
  const key = ['project-access', groupId]
  const client = useQueryClient()
  const access = useQuery({ queryKey: key, queryFn: () => api(path) })
  const [username, setUsername] = useState('')
  const [role, setRole] = useState('viewer')
  const [issued, setIssued] = useState(null)
  const [confirmation, setConfirmation] = useState(null)
  const [copyStatus, setCopyStatus] = useState('')
  const grant = useMutation({
    mutationFn: () => api(path, { body: { username, role } }),
    onSuccess: (result) => {
      setUsername('')
      setIssued(result)
      setCopyStatus('')
      return client.invalidateQueries({ queryKey: key })
    },
  })
  const change = useMutation({
    mutationFn: ({ type, id, role }) => api(`${path}/${type}/${encodeURIComponent(id)}`, {
      method: role ? 'PUT' : 'DELETE',
      body: role ? { role } : undefined,
    }),
    onSuccess: (_result, { type }) => {
      if (type === 'invitations') {
        setIssued(null)
        setCopyStatus('')
      }
      setConfirmation(null)
      return client.invalidateQueries({ queryKey: key })
    },
  })
  function closeConfirmation() {
    if (change.isPending) return
    setConfirmation(null)
    change.reset()
  }

  const busy = grant.isPending || change.isPending
  const link = issued?.token ? `${window.location.origin}/invite#token=${issued.token}` : ''

  return <Card className="space-y-5">
    <div>
      <h2 className="text-lg font-semibold">Project access</h2>
      <p className="mt-1 text-sm text-muted">Viewers can see releases. Operators can promote approved releases. Project admins can also review releases and manage Viewers and Operators.</p>
    </div>
    <form className="grid items-end gap-3 md:grid-cols-[minmax(0,1fr)_minmax(9rem,12rem)_auto]" onSubmit={(event) => {
      event.preventDefault()
      grant.mutate()
    }}>
      <Input label="Teammate username" value={username} required minLength={3} maxLength={64} onChange={(event) => setUsername(event.target.value)} />
      <SelectField label="Project role" value={role} onChange={setRole} options={grantRoles} disabled={busy} />
      <Button type="submit" className="min-h-[var(--control-lg)]" loading={grant.isPending} disabled={busy || username.trim().length < 3}>Grant access</Button>
    </form>
    {grant.error && <ErrorState error={grant.error} />}
    {link ? <div className="space-y-2 rounded-[var(--radius-md)] border bg-surface-inset p-4">
      <p className="text-sm text-muted">Share this one-time link privately with {issued.username}. It expires {formatTime(issued.expires_at)}.</p>
      <div className="flex flex-wrap items-end gap-2">
        <div className="min-w-0 flex-1"><Input label="Invitation link" readOnly value={link} onFocus={(event) => event.target.select()} /></div>
        {navigator.clipboard && <Button variant="secondary" className="min-h-[var(--control-lg)]" onClick={async () => {
          try {
            await navigator.clipboard.writeText(link)
            setCopyStatus('Link copied.')
          } catch {
            setCopyStatus('Select the link and copy it manually.')
          }
        }}>Copy link</Button>}
      </div>
      <p className="text-sm text-muted" role="status">{copyStatus}</p>
    </div> : issued && <p className="text-sm text-success" role="status">Access granted to {issued.username}.</p>}
    {access.isLoading && <LoadingState label="Loading project access" />}
    {access.error && <ErrorState error={access.error} retry={access.refetch} />}
    {access.data && <>
      <section aria-label="Project members">
        <h3 className="mb-2 text-sm font-semibold">Members</h3>
        {access.data.members.length === 0 ? <p className="text-sm text-muted">No teammates have access yet.</p> :
          <ul className="divide-y rounded-[var(--radius-md)] border">
            {access.data.members.map((member) => <li key={member.id} className="flex flex-wrap items-center justify-between gap-3 p-3">
              <span className="min-w-0 break-all text-sm font-medium">{member.username}</span>
              {installationOwner || member.role !== 'admin' ? <div className="flex flex-wrap items-center gap-2">
                <SelectField label={`Role for ${member.username}`} value={member.role} options={grantRoles} disabled={busy} onChange={(role) => {
                  if (role !== member.role) change.mutate({ type: 'members', id: member.id, role })
                }} />
                <Button variant="ghost" disabled={busy} aria-label={`Remove ${member.username}`} onClick={() => setConfirmation({ type: 'members', ...member })}>Remove</Button>
              </div> : <span className="text-sm text-muted">Project admin</span>}
            </li>)}
          </ul>}
      </section>
      {access.data.invitations.length > 0 && <section aria-label="Pending invitations">
        <h3 className="mb-2 text-sm font-semibold">Pending invitations</h3>
        <ul className="divide-y rounded-[var(--radius-md)] border">
          {access.data.invitations.map((invite) => <li key={invite.id} className="flex flex-wrap items-center justify-between gap-3 p-3">
            <div className="min-w-0">
              <p className="break-all text-sm font-medium">{invite.username}</p>
              <p className="mt-1 text-xs capitalize text-muted">{invite.role} / Expires {formatTime(invite.expires_at)}</p>
            </div>
            {(installationOwner || invite.role !== 'admin') && <Button variant="ghost" disabled={busy} aria-label={`Revoke invitation for ${invite.username}`} onClick={() => setConfirmation({ type: 'invitations', ...invite })}>Revoke</Button>}
          </li>)}
        </ul>
      </section>}
    </>}
    {change.error && !confirmation && <ErrorState error={change.error} />}
    {confirmation && <Dialog open destructive title={confirmation.type === 'members' ? 'Remove project member?' : 'Revoke invitation?'}
      onClose={closeConfirmation}
      description={`${confirmation.username} will lose access through this ${confirmation.type === 'members' ? 'membership' : 'invitation'}.`}
      actions={<>
        <Button variant="secondary" disabled={change.isPending} onClick={closeConfirmation}>Cancel</Button>
        <Button variant="danger" loading={change.isPending} onClick={() => change.mutate({ type: confirmation.type, id: confirmation.id })}>
          {confirmation.type === 'members' ? 'Remove member' : 'Revoke invitation'}
        </Button>
      </>}>
      {change.error && <ErrorState error={change.error} />}
    </Dialog>}
  </Card>
}
