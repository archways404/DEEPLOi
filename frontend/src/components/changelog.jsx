import { lazy, Suspense, useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { ExternalLink, Newspaper } from 'lucide-react'
import { useAuth } from '../app/providers'
import { api } from '../lib/api'
import { cn } from '../lib/utils'
import { Button, Dialog, ErrorState, LoadingState } from './ui'

const Markdown = lazy(() => import('react-markdown'))
const changelogUrl = 'https://changelog.k14net.org/changelog/cmx8y47lk000anv9te5z7h1bv'
const releaseDate = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium' })

export function ChangelogButton({ iconOnly = false }) {
  const { bootstrap } = useAuth()
  const [open, setOpen] = useState(false)
  const icon = <Newspaper className="size-4 shrink-0" aria-hidden="true" />
  if (bootstrap?.public_demo) {
    return <a href={changelogUrl} target="_blank" rel="noreferrer" aria-label="Open changelog"
      title="Open changelog" className={cn('inline-flex min-h-9 items-center justify-center gap-2 rounded-[var(--radius-sm)] text-sm hover:bg-surface-raised', iconOnly ? 'size-9' : 'px-3')}>
      {icon}{!iconOnly && 'Changelog'}
    </a>
  }

  return <>
    <Button size="sm" variant="ghost" className={iconOnly ? 'size-9 p-0' : undefined}
      aria-label="Open changelog" title="Open changelog" aria-haspopup="dialog" onClick={() => setOpen(true)}>
      {icon}{!iconOnly && 'Changelog'}
    </Button>
    {open && <ChangelogDialog onClose={() => setOpen(false)} />}
  </>
}

function ChangelogDialog({ onClose }) {
  const releases = useQuery({
    queryKey: ['changelog'],
    queryFn: ({ signal }) => api('/changelog', { signal }),
    staleTime: 5 * 60_000,
    retry: false,
  })

  return <Dialog open title="Changelog" size="lg" onClose={onClose} actions={<>
    <a href={changelogUrl} target="_blank" rel="noreferrer"
      className="inline-flex min-h-9 items-center gap-2 px-2 text-sm font-medium text-accent-strong hover:underline">
      Open in Changerawr <ExternalLink className="size-4" aria-hidden="true" />
    </a>
    <Button size="sm" variant="secondary" onClick={onClose}>Close</Button>
  </>}>
    {releases.isPending ? <LoadingState label="Loading the changelog" />
      : releases.error ? <ErrorState error={releases.error} retry={releases.refetch} />
      : releases.data.length ? <ul className="divide-y">
        {releases.data.map((release) => <li key={release.id} className="py-4 first:pt-0 last:pb-0">
          <div className="flex flex-wrap items-baseline justify-between gap-2">
            <h3 className="break-words font-semibold">{release.title}</h3>
            <time className="text-xs text-muted" dateTime={release.publishedAt}>{releaseDate.format(new Date(release.publishedAt))}</time>
          </div>
          {release.excerpt && <p className="mt-2 text-sm leading-6 text-muted">{release.excerpt}</p>}
          <ReleaseNotes release={release} />
        </li>)}
      </ul> : <p className="text-sm text-muted">No releases have been published yet.</p>}
  </Dialog>
}

function ReleaseNotes({ release }) {
  const [expanded, setExpanded] = useState(false)
  const notes = useQuery({
    queryKey: ['changelog', release.id],
    queryFn: ({ signal }) => api(`/changelog/${encodeURIComponent(release.id)}`, { signal }),
    enabled: expanded,
    staleTime: 5 * 60_000,
    retry: false,
  })
  return <details className="mt-2" onToggle={(event) => setExpanded(event.currentTarget.open)}>
    <summary className="min-h-9 cursor-pointer py-2 text-sm font-medium text-accent-strong">
      Release notes <span className="sr-only">for {release.title}</span>
    </summary>
    {expanded && (notes.isPending ? <p role="status" className="mt-2 text-sm text-muted">Loading release notes</p>
      : notes.error ? <ErrorState error={notes.error} retry={notes.refetch} />
      : <Suspense fallback={<p role="status" className="mt-2 text-sm text-muted">Loading release notes</p>}>
        <div className="mt-2 max-w-[75ch] space-y-3 break-words text-sm leading-6 [&_h3]:mt-4 [&_h3]:font-semibold [&_li]:ml-5 [&_ol]:list-decimal [&_pre]:overflow-x-auto [&_ul]:list-disc">
          <Markdown skipHtml disallowedElements={['img']} urlTransform={externalNoteUrl} components={noteComponents}>
            {notes.data.content}
          </Markdown>
        </div>
      </Suspense>)}
    <a href={`${changelogUrl}/${encodeURIComponent(release.id)}`} target="_blank" rel="noreferrer"
      className="mt-2 inline-flex min-h-9 items-center gap-2 text-sm font-medium text-accent-strong hover:underline">
      View on Changerawr <ExternalLink className="size-3.5" aria-hidden="true" />
    </a>
  </details>
}

const noteComponents = {
  h1: 'h3', h2: 'h3', h4: 'h3', h5: 'h3', h6: 'h3',
  a: ({ href, children }) => href
    ? <a href={href} target="_blank" rel="noreferrer" className="text-accent-strong underline">{children}</a>
    : <span>{children}</span>,
}

function externalNoteUrl(value) {
  if (!URL.canParse(value, changelogUrl)) return ''
  const url = new URL(value, changelogUrl)
  return url.protocol === 'https:' && !url.username && !url.password ? url.href : ''
}
