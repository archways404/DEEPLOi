import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { createPath, matchPath, NavLink, Navigate, Outlet, useLocation, useParams, useSearchParams } from 'react-router'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Activity, AlertTriangle, Blocks, Boxes, Bug, ChevronRight, CircleGauge, CloudCog, FlaskConical, FolderGit2, GitFork, Layers3, LogOut, Menu, Moon, Radar, Route, Search, Server, Settings, Sun, TerminalSquare, X } from 'lucide-react'
import { useAuth } from './providers'
import { queries } from '../lib/api'
import { Button, ErrorState, LoadingState, Status } from '../components/ui'
import { cn } from '../lib/utils'
import { ChangelogButton, ChangelogProvider } from '../components/changelog'
import { CommandPalette } from '../components/command-palette'
import { WorkspaceTerminal } from '../components/workspace-terminal'
import { TerminalPanelContext, terminalPanelId } from '../lib/terminal-panel'

export function AppGate() {
  const auth = useAuth()
  const location = useLocation()
  if (auth.loading) return <div className="grid min-h-screen place-items-center"><LoadingState label="Starting DEEPLOi" /></div>
  if (auth.error) return <div className="mx-auto max-w-xl p-6"><ErrorState error={auth.error} /></div>
  if (auth.configured === false && location.pathname !== '/setup') return <Navigate to="/setup" replace />
  if (location.pathname === '/invite' && !auth.bootstrap?.demo_mode) return <Outlet />
  if (auth.configured === true && !auth.user && location.pathname !== '/login') {
    return <Navigate to="/login" state={{ returnTo: createPath(location) }} replace />
  }
  if (auth.user && ['/login', '/setup'].includes(location.pathname)) {
    const destination = location.pathname === '/setup' ? auth.setupDestination : internalDestination(location.state?.returnTo)
    return <Navigate to={destination || '/dashboard'} replace />
  }
  if (auth.user?.role === 'member' && !/^\/projects(?:\/groups\/[^/]+)?\/?$/i.test(location.pathname)) {
    return <Navigate to="/projects" replace />
  }
  if (auth.bootstrap?.public_demo && /^\/(?:settings|integrations|projects\/import|projects\/[^/]+\/(?:secrets|settings))\/?$/i.test(location.pathname)) {
    return <Navigate to="/dashboard" replace />
  }
  return <Outlet />
}

function internalDestination(path) {
  if (typeof path !== 'string' || !path.startsWith('/')) return null
  if (!URL.canParse(path, window.location.origin)) return null
  const parsed = new URL(path, window.location.origin)
  if (parsed.origin !== window.location.origin || parsed.pathname.startsWith('//') || /^\/(login|setup)\/?$/i.test(parsed.pathname)) return null
  return createPath(parsed)
}

const navigationGroups = [
  { label: 'Operate', items: [['/dashboard', 'Overview', CircleGauge], ['/projects', 'Projects', FolderGit2], ['/applications', 'Applications', Layers3], ['/deployments', 'Deployments', Boxes]] },
  { label: 'Infrastructure', items: [['/destinations', 'Destinations', Server], ['/clusters', 'Kubernetes', CloudCog], ['/topology', 'Topology', GitFork], ['/routes', 'Routes', Route], ['/integrations', 'Integrations', Blocks]] },
  { label: 'Observe', items: [['/issues', 'Issues', AlertTriangle], ['/observability', 'Observability', Radar], ['/activity', 'Activity', Activity], ['/settings', 'Settings', Settings]] },
]

const routeTitles = { dashboard: 'Overview', applications: 'Application control', projects: 'Projects', deployments: 'Runtime deployments', destinations: 'Deployment destinations', clusters: 'Kubernetes', topology: 'Cluster topology', issues: 'Operational issues', observability: 'Observability', routes: 'Traffic routes', integrations: 'Connections', activity: 'Activity ledger', settings: 'Readiness and recovery' }

export function AppLayout() {
  const { user } = useAuth()
  return <ChangelogProvider key={user?.id}>
    {user?.role === 'member' ? <ProjectMemberLayout /> : <OwnerLayout />}
  </ChangelogProvider>
}

function BugReportLink({ className }) {
  const version = useAuth().bootstrap?.version
  const url = new URL('https://github.com/archways404/DEEPLOi/issues/new')
  url.searchParams.set('template', 'bug-report.yml')
  if (version) url.searchParams.set('version', version)

  return <a href={url.href} target="_blank" rel="noopener noreferrer"
    className={cn('inline-flex min-h-9 items-center gap-2 rounded-[var(--radius-sm)] px-3 text-sm font-medium', className)}>
    <Bug className="size-4 shrink-0" aria-hidden="true" />
    Report a bug
  </a>
}

function ProjectMemberLayout() {
  const auth = useAuth()
  const [theme, setTheme] = useState(() => localStorage.getItem('deplj-theme') || 'dark')
  const [signOutError, setSignOutError] = useState(null)
  useEffect(() => {
    document.documentElement.dataset.theme = theme
    localStorage.setItem('deplj-theme', theme)
  }, [theme])
  return <div className="min-h-dvh bg-canvas text-foreground">
    <header className="border-b bg-surface">
      <div className="mx-auto flex max-w-6xl flex-wrap items-center justify-between gap-3 px-4 py-3 sm:px-8">
        <Brand home="/projects" />
        <div className="flex flex-wrap items-center gap-2">
          <ChangelogButton />
          <BugReportLink className="text-muted hover:bg-surface-raised hover:text-foreground" />
          <span className="break-all px-2 text-sm text-muted">{auth.user.username}</span>
          <Button size="sm" variant="ghost" onClick={() => setTheme(theme === 'dark' ? 'light' : 'dark')}>
            {theme === 'dark' ? 'Light theme' : 'Dark theme'}
          </Button>
          <Button size="sm" variant="secondary" onClick={() => auth.signOut().catch(setSignOutError)}>Sign out</Button>
        </div>
      </div>
    </header>
    <main className="mx-auto max-w-6xl px-4 py-6 sm:px-8 sm:py-10">
      {signOutError && <ErrorState error={signOutError} />}
      <Outlet />
    </main>
  </div>
}

function OwnerLayout() {
  const [open, setOpen] = useState(false)
  const mainContent = useRef(null)
  const [terminalOpen, setTerminalOpen] = useState(false)
  const [terminalSource, setTerminalSource] = useState(null)
  const terminalTrigger = useRef(null)
  const menuButton = useRef(null)
  const closeMenuButton = useRef(null)
  const [commandOpen, setCommandOpen] = useState(false)
  const [theme, setTheme] = useState(() => localStorage.getItem('deplj-theme') || 'dark')
  const auth = useAuth()
  const location = useLocation()
  const [searchParams, setSearchParams] = useSearchParams()
  const deploymentId = (matchPath('/deployments', location.pathname) || matchPath('/projects/:projectId/logs', location.pathname))
    && !searchParams.get('inspect') ? searchParams.get('focus') : null
  const deploymentOutput = useMemo(() => deploymentId ? { deploymentId } : null, [deploymentId])
  const showTerminal = terminalOpen || Boolean(deploymentOutput)
  useEffect(() => {
    if (!deploymentId) return
    const active = document.activeElement
    terminalTrigger.current = mainContent.current?.contains(active) ? active : null
    document.getElementById(terminalPanelId)?.focus({ preventScroll: true })
  }, [deploymentId])
  const queryClient = useQueryClient()
  const demo = Boolean(auth.bootstrap?.demo_mode)
  const publicDemo = Boolean(auth.bootstrap?.public_demo)
  const rootRoute = location.pathname.split('/').filter(Boolean)[0] || 'dashboard'
  useEffect(() => {
    document.documentElement.classList.toggle('dark', theme === 'dark')
    document.documentElement.dataset.theme = theme
  }, [theme])
  useEffect(() => {
    document.title = `${routeTitles[rootRoute] || 'Project workspace'} | DEEPLOi`
  }, [rootRoute])
  useEffect(() => {
    mainContent.current?.scrollTo({ top: 0, left: 0, behavior: 'instant' })
  }, [location.pathname])
  useEffect(() => {
    const onKeyDown = (event) => {
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'k') {
        event.preventDefault()
        if (!commandOpen && document.querySelector('.workspace-dialog:modal')) return
        setCommandOpen((value) => !value)
      }
    }
    document.addEventListener('keydown', onKeyDown)
    return () => document.removeEventListener('keydown', onKeyDown)
  }, [commandOpen])
  useEffect(() => {
    if (publicDemo) return
    const stream = new EventSource('/api/events')
    stream.onmessage = () => {
      for (const key of ['dashboard', 'issues', 'jobs', 'releases', 'audit', 'clusters', 'project-xray']) queryClient.invalidateQueries({ queryKey: [key] })
    }
    return () => stream.close()
  }, [publicDemo, queryClient])
  const closeNavigation = useCallback(() => {
    setOpen(false)
    menuButton.current?.focus()
  }, [])
  useEffect(() => {
    if (!open) return
    closeMenuButton.current?.focus()
    const onEscape = (event) => {
      if (event.key === 'Escape') closeNavigation()
    }
    const desktop = window.matchMedia('(min-width: 64rem)')
    const onDesktop = (event) => { if (event.matches) setOpen(false) }
    document.addEventListener('keydown', onEscape)
    desktop.addEventListener('change', onDesktop)
    return () => {
      document.removeEventListener('keydown', onEscape)
      desktop.removeEventListener('change', onDesktop)
    }
  }, [open, closeNavigation])
  const openTerminal = useCallback((source) => {
    terminalTrigger.current = document.activeElement
    setTerminalSource(source)
    setTerminalOpen(true)
    requestAnimationFrame(() => document.getElementById(terminalPanelId)?.focus({ preventScroll: true }))
  }, [])
  function closeTerminal() {
    setTerminalOpen(false)
    if (deploymentId) {
      setTerminalSource(deploymentOutput)
      setSearchParams((current) => {
        const next = new URLSearchParams(current)
        next.delete('focus')
        return next
      }, { replace: true, preventScrollReset: true })
    }
    const trigger = terminalTrigger.current
    if (trigger?.isConnected && trigger.getClientRects().length) {
      trigger.focus({ preventScroll: true })
    } else {
      const toggles = document.querySelectorAll('[aria-controls="' + terminalPanelId + '"]')
      Array.from(toggles).find((button) => button.getClientRects().length)?.focus()
    }
  }

  function toggleTheme() {
    const next = theme === 'dark' ? 'light' : 'dark'
    setTheme(next)
    localStorage.setItem('deplj-theme', next)
  }
  const themeLabel = `Use ${theme === 'dark' ? 'light' : 'dark'} theme`
  const ThemeIcon = theme === 'dark' ? Sun : Moon
  const terminalToggle = <Button type="button" variant="ghost" size="sm"
    className={cn('size-9 shrink-0 p-0', showTerminal && 'bg-surface-muted text-foreground')}
    aria-label="Toggle terminal panel" title="Toggle terminal panel" aria-controls={terminalPanelId}
    aria-expanded={showTerminal} onClick={() => {
      if (showTerminal) closeTerminal()
      else { terminalTrigger.current = document.activeElement; setTerminalOpen(true) }
    }}>
    <TerminalSquare className="size-4" aria-hidden="true" />
  </Button>
  return <TerminalPanelContext.Provider value={openTerminal}>
  <div className="flex h-dvh flex-col overflow-hidden bg-canvas text-foreground">
    <a href="#main-content" className="fixed left-4 top-4 z-[60] -translate-y-24 rounded-[var(--radius-sm)] bg-accent px-4 py-2 text-sm font-semibold text-accent-ink transition-transform focus:translate-y-0 motion-reduce:transition-none">Skip to main content</a>
    <header className="relative z-30 flex h-14 shrink-0 items-center justify-between gap-1 border-b bg-canvas/95 px-2 backdrop-blur sm:px-3 lg:hidden">
      <Brand compact />
      <div className="flex shrink-0 items-center gap-1">
        <Button variant="ghost" size="sm" className="size-9 p-0" onClick={() => setCommandOpen(true)} aria-label="Open command center"><Search className="size-4" aria-hidden="true" /></Button>
        <ChangelogButton iconOnly />
        {terminalToggle}
        <Button variant="ghost" size="sm" className="size-9 p-0" onClick={toggleTheme} aria-label={themeLabel}><ThemeIcon className="size-4" aria-hidden="true" /></Button>
        <Button ref={menuButton} variant="ghost" size="sm" className="size-9 p-0" onClick={() => setOpen(true)} aria-expanded={open} aria-controls="primary-navigation" aria-label="Open navigation"><Menu className="size-5" aria-hidden="true" /></Button>
      </div>
    </header>
    <aside id="primary-navigation" className={cn('fixed inset-y-0 left-0 z-40 flex w-72 max-w-[calc(100vw-2rem)] flex-col border-r border-border bg-sidebar text-sidebar-foreground transition-transform duration-[var(--duration-normal)] motion-reduce:transition-none lg:visible lg:translate-x-0', open ? 'visible translate-x-0' : 'invisible -translate-x-full')} aria-label="Primary navigation">
      <div className="flex h-16 shrink-0 items-center justify-between border-b border-border px-5"><Brand inverse /><Button ref={closeMenuButton} variant="ghost" size="sm" className="text-sidebar-muted hover:bg-sidebar-raised hover:text-sidebar-foreground lg:hidden" aria-label="Close navigation" onClick={closeNavigation}><X className="size-5" aria-hidden="true" /></Button></div>
      <nav className="scroll-cue flex-1 overflow-y-auto px-3 py-5">
        {navigationGroups.map((group) => <div key={group.label} className="mb-6"><p className="mb-2 px-3 font-mono text-[0.625rem] font-semibold uppercase tracking-[0.16em] text-sidebar-muted">{group.label}</p><div className="grid gap-1">{group.items.filter(([to]) => !publicDemo || !['/integrations', '/settings'].includes(to)).map(([to, label, Icon]) => <NavLink key={to} to={to} onClick={() => setOpen(false)} className={({ isActive }) => cn('group flex min-h-10 items-center gap-3 rounded-[var(--radius-sm)] px-3 text-sm font-medium text-sidebar-muted transition-colors duration-[var(--duration-fast)] hover:bg-sidebar-raised hover:text-sidebar-foreground', isActive && 'bg-sidebar-raised text-sidebar-foreground')}><Icon className="size-4.5" aria-hidden="true" /><span className="flex-1">{label}</span><span className="size-1.5 rounded-full bg-accent opacity-0 transition-opacity group-aria-[current=page]:opacity-100" /></NavLink>)}</div></div>)}
        <BugReportLink className="min-h-10 w-full text-sidebar-muted hover:bg-sidebar-raised hover:text-sidebar-foreground" />
      </nav>
      <div className="shrink-0 border-t border-border p-4">
        {demo && <div className="mb-3 flex items-center gap-2 rounded-[var(--radius-sm)] bg-sidebar-raised px-3 py-2 text-xs font-medium text-sidebar-foreground"><FlaskConical className="size-4 text-accent" aria-hidden="true" />Simulated workspace</div>}
        <div className="flex items-center gap-3"><span className="grid size-9 shrink-0 place-items-center rounded-[var(--radius-sm)] bg-sidebar-raised font-mono text-xs font-semibold text-sidebar-foreground">{auth.user?.username?.slice(0, 2).toUpperCase()}</span><div className="min-w-0 flex-1"><p className="truncate text-sm font-semibold">{auth.user?.username}</p><p className="text-xs text-sidebar-muted">{publicDemo ? 'Public demo' : 'Owner account'}</p></div><Button variant="ghost" size="sm" className="hidden text-sidebar-muted hover:bg-sidebar-raised hover:text-sidebar-foreground lg:inline-flex" onClick={toggleTheme} aria-label={themeLabel}><ThemeIcon className="size-4" aria-hidden="true" /></Button></div>
        {!demo && <Button className="mt-3 w-full border-border bg-transparent text-sidebar-muted hover:bg-sidebar-raised hover:text-sidebar-foreground" variant="secondary" size="sm" onClick={() => auth.signOut()}><LogOut className="size-4" />Sign out</Button>}
      </div>
    </aside>
    {open && <button className="fixed inset-0 z-30 bg-[var(--overlay)] lg:hidden" tabIndex={-1} aria-label="Dismiss navigation overlay" onClick={closeNavigation} />}
    <div className="flex min-h-0 min-w-0 flex-1 flex-col lg:pl-72">
      <div className="relative z-20 hidden h-16 shrink-0 items-center justify-between border-b bg-canvas/90 px-8 backdrop-blur lg:flex"><div><p className="font-mono text-[0.625rem] font-semibold uppercase tracking-[0.14em] text-muted">DEEPLOi control plane</p><p className="mt-1 text-sm font-semibold">{routeTitles[rootRoute] || 'Project workspace'}</p></div><button type="button" onClick={() => setCommandOpen(true)} className="group mx-6 flex min-h-9 w-full max-w-md items-center gap-2 rounded-[var(--radius-sm)] border bg-surface px-3 text-left text-xs text-muted transition-colors hover:border-border-strong hover:bg-surface-raised hover:text-foreground"><Search className="size-3.5" aria-hidden="true" /><span className="flex-1">Search workspaces and actions</span><kbd className="rounded border bg-surface-inset px-1.5 py-0.5 font-mono text-[0.625rem] group-hover:border-border-strong">Ctrl K</kbd></button><div className="flex items-center gap-3"><span className="flex shrink-0 items-center gap-2 font-mono text-xs text-muted"><span className="size-2 rounded-full bg-success" />Control plane online</span>{demo && <span className="shrink-0 rounded-full bg-accent-soft px-3 py-1 font-mono text-[0.6875rem] font-semibold uppercase tracking-[0.08em] text-accent-strong">Demo data</span>}<ChangelogButton iconOnly />{terminalToggle}</div></div>
      {demo && <div className="shrink-0 border-b border-accent/30 bg-accent-soft px-4 py-2 text-center text-xs font-medium text-accent-strong lg:px-8"><span className="font-semibold">Simulation mode.</span> {publicDemo ? 'Explore sample workloads and simulate releases in this tab.' : 'Actions on the overview change sample data only.'}</div>}
      <main ref={mainContent} id="main-content" tabIndex={-1} className="app-grid min-h-0 min-w-0 flex-1 overflow-x-hidden overflow-y-auto"><div className="mx-auto min-w-0 max-w-[96rem] p-4 sm:p-6 lg:p-8 xl:p-10"><Outlet /></div></main>
      <WorkspaceTerminal open={showTerminal} onClose={closeTerminal} source={deploymentOutput || terminalSource} />
    </div>
    <CommandPalette publicDemo={publicDemo} open={commandOpen} onClose={() => setCommandOpen(false)} />
  </div>
  </TerminalPanelContext.Provider>
}

function Brand({ inverse = false, home = "/dashboard", compact = false }) {
  const version = useAuth().bootstrap?.version
  return <NavLink to={home} className={cn('flex items-center gap-3 font-semibold tracking-tight', compact && 'gap-1.5 sm:gap-3', inverse ? 'text-sidebar-foreground' : 'text-foreground')}><span className="relative shrink-0"><img src="/deeploi-logo.png" alt="" width="32" height="32" className="size-8" /><span className="absolute -right-0.5 -top-0.5 size-2 rounded-full border border-sidebar bg-success" aria-hidden="true" /></span><span>DEEPLOi</span><span className={cn('font-mono text-[0.625rem] font-medium', compact && 'hidden min-[380px]:inline', inverse ? 'text-sidebar-muted' : 'text-muted')}>{version && `v${version}`}</span></NavLink>
}

const projectTabs = [['', 'X-ray'], ['environments', 'Environments'], ['releases', 'Releases'], ['logs', 'Logs'], ['routes', 'Routes'], ['secrets', 'Variables'], ['settings', 'Settings']]

export function ProjectLayout() {
  const { projectId } = useParams()
  const publicDemo = Boolean(useAuth().bootstrap?.public_demo)
  const query = useQuery({ queryKey: ['project', projectId], queryFn: () => queries.project(projectId) })
  if (query.isLoading) return <LoadingState label="Loading project" />
  if (query.error) return <ErrorState error={query.error} retry={query.refetch} />
  const project = query.data
  const sourceLabel = project.repository.provider === 'oci' ? project.source_strategy?.image : `${project.repository.owner}/${project.repository.name}`
  return <div><div className="mb-7 flex flex-wrap items-start justify-between gap-4"><div className="min-w-0"><div className="mb-3 flex items-center gap-2 font-mono text-xs text-muted"><NavLink to="/projects" className="inline-flex min-h-6 items-center hover:text-foreground">Projects</NavLink><ChevronRight className="size-3.5 shrink-0" aria-hidden="true" />{project.group_id && <><NavLink to={`/projects/groups/${project.group_id}`} className="inline-flex min-h-6 items-center break-words hover:text-foreground">{project.group_name}</NavLink><ChevronRight className="size-3.5 shrink-0" aria-hidden="true" /></>}<span className="break-words">{project.name}</span></div><h1 className="text-4xl font-semibold tracking-[-0.04em] sm:text-5xl">{project.name}</h1><p className="mt-3 max-w-[70ch] break-all font-mono text-sm text-muted">{sourceLabel}</p></div><Status value={project.status} /></div><nav className="scroll-cue mb-7 flex gap-1 overflow-x-auto border-b" aria-label="Project sections">{projectTabs.filter(([path]) => !publicDemo || !['secrets', 'settings'].includes(path)).map(([path, label]) => <NavLink key={label} to={`/projects/${projectId}/${path}`} end={path === ''} className={({ isActive }) => cn('min-h-11 shrink-0 border-b-2 border-transparent px-3 text-sm font-medium text-muted transition-colors hover:text-foreground', isActive && 'border-accent text-foreground')}>{label}</NavLink>)}</nav><Outlet context={{ project }} /></div>
}
