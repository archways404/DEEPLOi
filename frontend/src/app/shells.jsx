import { useEffect, useState } from 'react'
import { NavLink, Navigate, Outlet, useLocation, useParams } from 'react-router'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Activity, Blocks, Box, Boxes, ChevronRight, CircleGauge, FolderGit2, LogOut, Menu, Moon, Route, Settings, Sun, X } from 'lucide-react'
import { useAuth } from './providers'
import { queries } from '../lib/api'
import { Button, ErrorState, LoadingState, Status } from '../components/ui'
import { cn } from '../lib/utils'

export function AppGate() {
  const auth = useAuth()
  const location = useLocation()
  if (auth.loading) return <div className="grid min-h-screen place-items-center"><LoadingState label="Starting DEPLj" /></div>
  if (auth.error) return <div className="mx-auto max-w-xl p-6"><ErrorState error={auth.error} /></div>
  if (auth.configured === false && location.pathname !== '/setup') return <Navigate to="/setup" replace />
  if (auth.configured === true && !auth.user && location.pathname !== '/login') return <Navigate to="/login" replace />
  if (auth.user && ['/login', '/setup'].includes(location.pathname)) return <Navigate to="/dashboard" replace />
  return <Outlet />
}

const mainNavigation = [
  ['/dashboard', 'Dashboard', CircleGauge], ['/projects', 'Projects', FolderGit2], ['/deployments', 'Deployments', Boxes],
  ['/routes', 'Routes', Route], ['/integrations', 'Integrations', Blocks], ['/activity', 'Activity', Activity], ['/settings', 'Settings', Settings],
]

export function AppLayout() {
  const [open, setOpen] = useState(false)
  const [theme, setTheme] = useState(() => localStorage.getItem('deplj-theme') || 'dark')
  const auth = useAuth()
  const queryClient = useQueryClient()
  useEffect(() => {
    const stream = new EventSource('/api/events')
    stream.onmessage = () => {
      queryClient.invalidateQueries({ queryKey: ['dashboard'] })
      queryClient.invalidateQueries({ queryKey: ['jobs'] })
      queryClient.invalidateQueries({ queryKey: ['releases'] })
    }
    return () => stream.close()
  }, [queryClient])
  function toggleTheme() {
    const next = theme === 'dark' ? 'light' : 'dark'
    setTheme(next)
    localStorage.setItem('deplj-theme', next)
    document.documentElement.classList.toggle('dark', next === 'dark')
    document.documentElement.dataset.theme = next
  }
  return <div className="min-h-screen bg-canvas text-foreground">
    <header className="sticky top-0 z-30 flex h-14 items-center justify-between border-b bg-canvas/95 px-4 backdrop-blur lg:hidden"><Brand /><Button variant="ghost" size="sm" onClick={() => setOpen(!open)} aria-expanded={open} aria-label="Toggle navigation">{open ? <X className="size-5" /> : <Menu className="size-5" />}</Button></header>
    <aside className={cn('fixed inset-y-0 left-0 z-40 w-64 border-r bg-surface p-4 transition-transform motion-reduce:transition-none lg:translate-x-0', open ? 'translate-x-0' : '-translate-x-full')} aria-label="Primary navigation">
      <div className="hidden h-10 items-center lg:flex"><Brand /></div>
      <nav className="mt-5 grid gap-1">{mainNavigation.map(([to, label, Icon]) => <NavLink key={to} to={to} onClick={() => setOpen(false)} className={({ isActive }) => cn('flex min-h-10 items-center gap-3 rounded-[var(--radius-sm)] px-3 text-sm font-medium text-muted transition hover:bg-surface-muted hover:text-foreground', isActive && 'bg-accent-soft text-accent-strong')}><Icon className="size-4.5" aria-hidden="true" />{label}</NavLink>)}</nav>
      <div className="absolute inset-x-4 bottom-4 border-t pt-4"><div className="mb-3 flex items-center justify-between gap-2"><div className="min-w-0"><p className="truncate text-sm font-semibold">{auth.user?.username}</p><p className="text-xs text-muted">Owner account</p></div><Button variant="ghost" size="sm" onClick={toggleTheme} aria-label={`Use ${theme === 'dark' ? 'light' : 'dark'} theme`}>{theme === 'dark' ? <Sun className="size-4" /> : <Moon className="size-4" />}</Button></div><Button className="w-full" variant="secondary" size="sm" onClick={() => auth.signOut()}><LogOut className="size-4" />Sign out</Button></div>
    </aside>
    {open && <button className="fixed inset-0 z-30 bg-[var(--overlay)] lg:hidden" aria-label="Close navigation" onClick={() => setOpen(false)} />}
    <main className="lg:pl-64"><div className="mx-auto max-w-[90rem] p-4 sm:p-6 lg:p-8"><Outlet /></div></main>
  </div>
}

function Brand() {
  return <NavLink to="/dashboard" className="flex items-center gap-2 font-semibold tracking-tight"><span className="grid size-8 place-items-center rounded-[var(--radius-sm)] bg-accent text-canvas"><Box className="size-4.5" aria-hidden="true" /></span><span>DEPLj</span><span className="rounded bg-surface-muted px-1.5 py-0.5 text-[0.625rem] font-semibold text-muted">0.0.1</span></NavLink>
}

const projectTabs = [['', 'Overview'], ['environments', 'Environments'], ['releases', 'Releases'], ['logs', 'Logs'], ['routes', 'Routes'], ['secrets', 'Secrets'], ['settings', 'Settings']]

export function ProjectLayout() {
  const { projectId } = useParams()
  const query = useQuery({ queryKey: ['project', projectId], queryFn: () => queries.project(projectId) })
  if (query.isLoading) return <LoadingState label="Loading project" />
  if (query.error) return <ErrorState error={query.error} retry={query.refetch} />
  const project = query.data
  return <div><div className="mb-6 flex flex-wrap items-start justify-between gap-4"><div><div className="mb-2 flex items-center gap-2 text-xs text-muted"><NavLink to="/projects" className="hover:text-foreground">Projects</NavLink><ChevronRight className="size-3.5" /><span>{project.name}</span></div><h1 className="text-3xl font-semibold tracking-tight sm:text-4xl">{project.name}</h1><p className="mt-2 text-sm text-muted">{project.repository.owner}/{project.repository.name}</p></div><Status value={project.status} /></div><nav className="mb-6 flex gap-1 overflow-x-auto border-b" aria-label="Project sections">{projectTabs.map(([path, label]) => <NavLink key={label} to={`/projects/${projectId}/${path}`} end={path === ''} className={({ isActive }) => cn('min-h-10 shrink-0 border-b-2 border-transparent px-3 text-sm font-medium text-muted hover:text-foreground', isActive && 'border-accent text-foreground')}>{label}</NavLink>)}</nav><Outlet context={{ project }} /></div>
}
