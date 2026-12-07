import { createContext, lazy, Suspense, useContext, useMemo, useRef, useState, useSyncExternalStore } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Link, useSearchParams } from 'react-router'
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
  // Keep read state for this session if browser storage is disabled.
  let fallback = ''
  return {
    read() {
      try {
        return localStorage.getItem(key) || fallback
      } catch {
        return fallback
      }
    },
    write(state) {
      fallback = JSON.stringify(state)
      try {
        localStorage.setItem(key, fallback)
      } catch {
        // Read state is still available in memory.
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

function parseReadState(value) {
  try {
    const { through, entries } = JSON.parse(value)
    return { through, entries: new Map(entries) }
  } catch {
    // Older versions saved a single date-and-ID marker for the whole changelog.
    return { through: value, entries: new Map() }
  }
}

function isUnread(release, { through, entries }) {
  if (entries.has(release.id)) return !entries.get(release.id)

  const [publishedAt, id] = through.split('|')
  const seenTime = Date.parse(publishedAt)
  const releaseTime = Date.parse(release.publishedAt)
  return !Number.isFinite(seenTime) || releaseTime > seenTime || (releaseTime === seenTime && release.id > id)
}

export function ChangelogProvider({ children }) {
  const { bootstrap, user } = useAuth()
  const publicDemo = Boolean(bootstrap?.public_demo)
  const [open, setOpen] = useState(false)
  const [params, setParams] = useSearchParams()
  const linkedId = params.get('changelog')
  const linkedRelease = user && !publicDemo && /^[a-z0-9]{1,64}$/i.test(linkedId ?? '') ? linkedId : null

  function closeLinkedRelease() {
    setParams((current) => {
      const next = new URLSearchParams(current)
      next.delete('changelog')
      return next
    }, { replace: true })
  }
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
  const readState = parseReadState(seen)
  const unreadIds = new Set(releases.data?.filter((release) => isUnread(release, readState)).map((release) => release.id))

  function setRead(ids, read) {
    const { through, entries } = parseReadState(store.read())
    for (const id of ids) entries.set(id, read)
    store.write({ through, entries: [...entries] })
  }

  return <ChangelogContext.Provider value={{
    publicDemo,
    unread: unreadIds.size > 0,
    show: () => setOpen(true),
  }}>
    {children}
    {linkedRelease && <LinkedReleaseDialog key={linkedRelease} id={linkedRelease} onClose={closeLinkedRelease} />}
    {open && !linkedRelease && <ChangelogDialog releases={releases} unreadIds={unreadIds} onSetRead={setRead} onClose={() => setOpen(false)} />}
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
      title="Open changelog" className={cn('inline-flex min-h-9 shrink-0 items-center justify-center gap-2 rounded-[var(--radius-sm)] text-sm hover:bg-surface-raised', iconOnly ? 'size-9' : 'px-3')}>
      {icon}{!iconOnly && 'Changelog'}
    </a>
  }

  const label = unread ? 'Open changelog, new entries' : 'Open changelog'
  return <Button size="sm" variant="ghost" className={iconOnly ? 'size-9 shrink-0 p-0' : 'shrink-0'}
    aria-label={label} title={label} aria-haspopup="dialog" onClick={show}>
    {icon}{!iconOnly && 'Changelog'}
  </Button>
}

function ChangelogDialog({ releases, unreadIds, onSetRead, onClose }) {
  const [unreadOnly, setUnreadOnly] = useState(false)
  const unreadFilter = useRef(null)
  const entries = releases.data ?? []
  const visibleEntries = unreadOnly ? entries.filter((release) => unreadIds.has(release.id)) : entries

  function setEntryRead(id, read) {
    if (unreadOnly && read) unreadFilter.current?.focus({ preventScroll: true })
    onSetRead([id], read)
  }

  return <Dialog open title="Changelog" size="lg" onClose={onClose} actions={<>
    <a href={changelogUrl} target="_blank" rel="noreferrer"
      className="inline-flex min-h-9 items-center gap-2 px-2 text-sm font-medium text-accent-strong hover:underline">
      Open in Changerawr <ExternalLink className="size-4" aria-hidden="true" />
    </a>
    <Button size="sm" variant="secondary" aria-disabled={!unreadIds.size}
      onClick={() => { if (unreadIds.size) onSetRead(unreadIds, true) }}>Mark all as read</Button>
    <Button size="sm" variant="secondary" onClick={onClose}>Close</Button>
  </>}>
    {releases.isPending ? <LoadingState label="Loading the changelog" />
      : releases.error ? <ErrorState error={releases.error} retry={releases.refetch} />
      : entries.length ? <>
        <div role="group" aria-label="Filter changelog" className="mb-4 flex flex-wrap gap-2">
          <Button type="button" size="sm" variant={unreadOnly ? 'ghost' : 'secondary'}
            aria-pressed={!unreadOnly} onClick={() => setUnreadOnly(false)}>All entries</Button>
          <Button ref={unreadFilter} type="button" size="sm" variant={unreadOnly ? 'secondary' : 'ghost'}
            aria-pressed={unreadOnly} onClick={() => setUnreadOnly(true)}>
            Unread <span className="font-mono tabular-nums">{unreadIds.size}</span>
          </Button>
        </div>
        {visibleEntries.length ? <ul className="divide-y">
          {visibleEntries.map((release) => {
            const unread = unreadIds.has(release.id)
            const action = unread ? 'Mark as read' : 'Mark as unread'
            return <li key={release.id} className="py-4 first:pt-0 last:pb-0">
              <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2">
                <div className="min-w-0">
                  <h3 className="break-words font-semibold">{release.title}</h3>
                  <div className="mt-1 flex flex-wrap items-center gap-2 text-xs">
                    <time className="text-muted" dateTime={release.publishedAt}>{releaseDate.format(new Date(release.publishedAt))}</time>
                    {unread && <span className="rounded-full bg-accent-soft px-2 py-0.5 font-medium text-accent-strong">Unread</span>}
                  </div>
                </div>
                <Button size="sm" variant="secondary" aria-label={`${action} — ${release.title}`}
                  onClick={() => setEntryRead(release.id, unread)}>{action}</Button>
              </div>
              {release.excerpt && <p className="mt-2 text-sm leading-6 text-muted">{release.excerpt}</p>}
              <ReleaseNotes release={release} />
            </li>
          })}
        </ul> : <p role="status" className="py-4 text-sm text-muted">You’re all caught up. There are no unread entries.</p>}
      </> : <p className="text-sm text-muted">No releases have been published yet.</p>}
  </Dialog>
}

function LinkedReleaseDialog({ id, onClose }) {
  const notes = useReleaseNotes(id, true)
  return <Dialog open title={notes.data?.title || 'Release notes'} size="lg" onClose={onClose} actions={<>
    <a href={`${changelogUrl}/${id}`} target="_blank" rel="noreferrer"
      className="inline-flex min-h-9 items-center gap-2 text-sm font-medium text-accent-strong hover:underline">
      View on Changerawr <ExternalLink className="size-3.5" aria-hidden="true" />
    </a>
    <Button size="sm" variant="secondary" onClick={onClose}>Close</Button>
  </>}>
    <ReleaseNotesContent notes={notes} />
  </Dialog>
}

function useReleaseNotes(id, enabled) {
  return useQuery({
    queryKey: ['changelog', id],
    queryFn: ({ signal }) => api(`/changelog/${encodeURIComponent(id)}`, { signal }),
    enabled,
    staleTime: 5 * 60_000,
    retry: false,
  })
}

function ReleaseNotes({ release }) {
  const [expanded, setExpanded] = useState(false)
  const notes = useReleaseNotes(release.id, expanded)
  return <details className="mt-2" onToggle={(event) => setExpanded(event.currentTarget.open)}>
    <summary className="min-h-9 cursor-pointer py-2 text-sm font-medium text-accent-strong">
      Release notes <span className="sr-only">for {release.title}</span>
    </summary>
    {expanded && <ReleaseNotesContent notes={notes} />}
    <div className="mt-2 flex flex-wrap gap-x-4">
      <Link to={`/projects?changelog=${encodeURIComponent(release.id)}`}
        className="inline-flex min-h-9 items-center text-sm font-medium text-accent-strong hover:underline">
        Permalink <span className="sr-only">for {release.title}</span>
      </Link>
      <a href={`${changelogUrl}/${encodeURIComponent(release.id)}`} target="_blank" rel="noreferrer"
        className="inline-flex min-h-9 items-center gap-2 text-sm font-medium text-accent-strong hover:underline">
        View on Changerawr <ExternalLink className="size-3.5" aria-hidden="true" />
      </a>
    </div>
  </details>
}

function ReleaseNotesContent({ notes }) {
  if (notes.isPending) return <p role="status" className="mt-2 text-sm text-muted">Loading release notes</p>
  if (notes.error) return <ErrorState error={notes.error} retry={notes.refetch} />
  return <Suspense fallback={<p role="status" className="mt-2 text-sm text-muted">Loading release notes</p>}>
    <div className="mt-2 max-w-[75ch] space-y-3 break-words text-sm leading-6 [&_h3]:mt-4 [&_h3]:font-semibold [&_li]:ml-5 [&_ol]:list-decimal [&_pre]:overflow-x-auto [&_ul]:list-disc">
      <Markdown skipHtml disallowedElements={['img']} urlTransform={externalNoteUrl} components={noteComponents}>
        {notes.data.content}
      </Markdown>
    </div>
  </Suspense>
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
