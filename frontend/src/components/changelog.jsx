import { createContext, lazy, Suspense, useContext, useEffect, useMemo, useState, useSyncExternalStore } from 'react'
import { useQuery } from '@tanstack/react-query'
import { ExternalLink, Newspaper } from 'lucide-react'
import { useAuth } from '../app/providers'
import { api } from '../lib/api'
import { cn } from '../lib/utils'
import { Button, Dialog, ErrorState, LoadingState } from './ui'

const Markdown = lazy(() => import('react-markdown'))
const changelogUrl = 'https://changelog.k14net.org/changelog/cmx8y47lk000anv9te5z7h1bv'
const releaseDate = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium' })

const ChangelogContext = createContext(null)

function seenStore(key) {
  const events = new EventTarget()
  // Keep the marker for this session if browser storage is disabled.
  let fallback = ''
  return {
    read() {
      try {
        return localStorage.getItem(key) || fallback
      } catch {
        return fallback
      }
    },
    mark(id) {
      fallback = id
      try {
        localStorage.setItem(key, id)
      } catch {
        // The in-memory marker still clears the dot.
      }
      events.dispatchEvent(new Event('change'))
    },
    subscribe(notify) {
      function onStorage(event) {
        if (event.key === key || event.key === null) {
          fallback = event.newValue || ''
          notify()
        }
      }
      events.addEventListener('change', notify)
      window.addEventListener('storage', onStorage)
      return () => {
        events.removeEventListener('change', notify)
        window.removeEventListener('storage', onStorage)
      }
    },
  }
}

function isUnread(latest, seen) {
  if (!latest) return false
  const [publishedAt, id] = seen.split('|')
  const seenTime = Date.parse(publishedAt)
  const latestTime = Date.parse(latest.publishedAt)
  return !Number.isFinite(seenTime) || latestTime > seenTime || (latestTime === seenTime && latest.id > id)
}

export function ChangelogProvider({ children }) {
  const { bootstrap, user } = useAuth()
  const publicDemo = Boolean(bootstrap?.public_demo)
  const [open, setOpen] = useState(false)
  const store = useMemo(() => seenStore(`deplj-changelog-seen:${user?.id}`), [user?.id])
  const seen = useSyncExternalStore(store.subscribe, store.read)
  const releases = useQuery({
    queryKey: ['changelog'],
    queryFn: ({ signal }) => api('/changelog', { signal }),
    enabled: Boolean(user) && !publicDemo,
    staleTime: 5 * 60_000,
    refetchInterval: 15 * 60_000,
    retry: false,
  })
  const latest = releases.data?.[0]
  useEffect(() => {
    if (open && releases.isSuccess && isUnread(latest, store.read())) {
      store.mark(`${latest.publishedAt}|${latest.id}`)
    }
  }, [open, releases.isSuccess, latest, store])

  return <ChangelogContext.Provider value={{
    publicDemo,
    unread: !open && isUnread(latest, seen),
    show: () => setOpen(true),
  }}>
    {children}
    {open && <ChangelogDialog releases={releases} onClose={() => setOpen(false)} />}
  </ChangelogContext.Provider>
}

export function ChangelogButton({ iconOnly = false }) {
  const { publicDemo, unread, show } = useContext(ChangelogContext)
  const icon = <span className="relative shrink-0">
    <Newspaper className="size-4" aria-hidden="true" />
    {unread && <span className="absolute -right-1 -top-1 size-2 rounded-full bg-accent ring-2 ring-surface" aria-hidden="true" />}
  </span>
  if (publicDemo) {
    return <a href={changelogUrl} target="_blank" rel="noreferrer" aria-label="Open changelog"
      title="Open changelog" className={cn('inline-flex min-h-9 items-center justify-center gap-2 rounded-[var(--radius-sm)] text-sm hover:bg-surface-raised', iconOnly ? 'size-9' : 'px-3')}>
      {icon}{!iconOnly && 'Changelog'}
    </a>
  }

  const label = unread ? 'Open changelog, new entries' : 'Open changelog'
  return <Button size="sm" variant="ghost" className={iconOnly ? 'size-9 p-0' : undefined}
    aria-label={label} title={label} aria-haspopup="dialog" onClick={show}>
    {icon}{!iconOnly && 'Changelog'}
  </Button>
}

function ChangelogDialog({ releases, onClose }) {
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
