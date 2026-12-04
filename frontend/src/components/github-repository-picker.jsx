import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../lib/api'
import { Button, Dialog, ErrorState, LoadingState, SelectField } from './ui'

export function GitHubRepositoryPicker({ accounts, onClose, onSelect }) {
  const [account, setAccount] = useState(accounts.length === 1 ? accounts[0].id : '')
  const [page, setPage] = useState(1)
  const repositories = useQuery({
    queryKey: ['github-repositories', account, page],
    queryFn: () => api(`/integrations/${encodeURIComponent(account)}/repositories?page=${page}`),
    enabled: Boolean(account),
  })
  return <Dialog open onClose={onClose} title="Choose a GitHub repository"
    actions={<Button variant="secondary" onClick={onClose}>Cancel</Button>}>
    <div className="space-y-4">
      <SelectField label="GitHub account" value={account} onChange={(id) => { setAccount(id); setPage(1) }}
        options={accounts.map(({ id, name }) => ({ value: id, label: name }))} />
      {account && (repositories.isPending ? <LoadingState label="Loading repositories" />
        : repositories.error ? <ErrorState error={repositories.error} retry={repositories.refetch} />
        : repositories.data.items.length ? <ul aria-label="GitHub repositories" className="divide-y rounded border">
          {repositories.data.items.map((repository) => <li key={repository.id}>
            <button type="button" className="flex min-h-11 w-full flex-wrap items-baseline justify-between gap-x-3 gap-y-1 px-3 py-2 text-left hover:bg-surface-raised"
              onClick={() => onSelect(repository, account)}>
              <span className="min-w-0 break-all text-sm font-medium">{repository.owner.login}/{repository.name}</span>
              <span className="text-xs text-muted">{repository.private ? 'Private' : 'Public'} / {repository.default_branch}</span>
            </button>
          </li>)}
        </ul> : <p className="text-sm text-muted">No repositories on this page.</p>)}
      {account && (page > 1 || repositories.data?.has_next) && <div className="flex items-center justify-between gap-2">
        <Button size="sm" variant="secondary" disabled={page === 1} onClick={() => setPage(page - 1)}>Previous</Button>
        <span aria-live="polite" className="text-sm text-muted">Page {page}</span>
        <Button size="sm" variant="secondary" disabled={!repositories.data?.has_next} onClick={() => setPage(page + 1)}>Next</Button>
      </div>}
      <Link to="/integrations" target="_blank" rel="noopener" className="inline-flex min-h-8 items-center text-sm font-medium text-accent-strong underline">
        Manage GitHub connections (new tab)
      </Link>
    </div>
  </Dialog>
}
