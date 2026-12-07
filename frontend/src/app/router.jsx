import { createBrowserRouter, Navigate } from 'react-router'
import { AppGate, AppLayout, ProjectLayout } from './shells'
import { LoadingState } from '../components/ui'

const pages = {
  applications: () => import('../pages/applications'),
  auth: () => import('../pages/auth'),
  clusters: () => import('../pages/clusters'),
  dashboard: () => import('../pages/dashboard'),
  demoPreview: () => import('../pages/demo-preview'),
  destinations: () => import('../pages/destinations'),
  issues: () => import('../pages/issues'),
  observability: () => import('../pages/observability'),
  operations: () => import('../pages/operations'),
  projects: () => import('../pages/projects'),
  projectGroups: () => import('../pages/project-groups'),
  states: () => import('../pages/states'),
  topology: () => import('../pages/topology'),
}

const page = (load, name, props) => async () => {
  const module = await load()
  const Component = module[name]
  return { Component: props ? () => <Component {...props} /> : Component, HydrateFallback: LoadingState }
}

export const router = createBrowserRouter([
  {
    element: <AppGate />,
    HydrateFallback: LoadingState,
    children: [
      { path: '/setup', lazy: page(pages.auth, 'SetupPage') },
      { path: '/login', lazy: page(pages.auth, 'AuthPage') },
      { path: '/invite', lazy: page(pages.auth, 'InvitationPage') },
      {
        element: <AppLayout />,
        HydrateFallback: LoadingState,
        children: [
          { index: true, element: <Navigate to="/dashboard" replace /> },
          { path: '/dashboard', lazy: page(pages.dashboard, 'DashboardPage') },
          { path: '/demo/preview', lazy: page(pages.demoPreview, 'DemoPreviewPage') },
          { path: '/applications', lazy: page(pages.applications, 'ApplicationsPage') },
          { path: '/projects', lazy: page(pages.projects, 'ProjectsPage') },
          { path: '/projects/groups/:groupId', lazy: page(pages.projectGroups, 'ProjectGroupPage') },
          { path: '/projects/import', lazy: page(pages.projects, 'ImportProjectPage') },
          { path: '/sample-deployment', lazy: page(pages.projects, 'ImportProjectPage', { sampleFlow: true }) },
          {
            path: '/projects/:projectId',
            element: <ProjectLayout />,
            children: [
              { index: true, lazy: page(pages.projects, 'ProjectOverviewPage') },
              { path: 'environments', lazy: page(pages.projects, 'EnvironmentsPage') },
              { path: 'releases', lazy: page(pages.projects, 'ReleasesPage') },
              { path: 'releases/:releaseId', lazy: page(pages.projects, 'ReleaseDetailPage') },
              { path: 'logs', lazy: page(pages.operations, 'DeploymentsPage', { embedded: true }) },
              { path: 'routes', lazy: page(pages.operations, 'RoutesPage', { embedded: true }) },
              { path: 'secrets', lazy: page(pages.projects, 'ProjectSecretsPage') },
              { path: 'settings', lazy: page(pages.projects, 'ProjectOverviewPage', { settings: true }) },
            ],
          },
          { path: '/deployments', lazy: page(pages.operations, 'DeploymentsPage') },
          { path: '/clusters', lazy: page(pages.clusters, 'ClustersPage') },
          { path: '/destinations', lazy: page(pages.destinations, 'DestinationsPage') },
          { path: '/topology', lazy: page(pages.topology, 'TopologyPage') },
          { path: '/observability', lazy: page(pages.observability, 'ObservabilityPage') },
          { path: '/issues', lazy: page(pages.issues, 'IssuesPage') },
          { path: '/integrations', lazy: page(pages.operations, 'IntegrationsPage') },
          { path: '/routes', lazy: page(pages.operations, 'RoutesPage') },
          { path: '/activity', lazy: page(pages.operations, 'ActivityPage') },
          { path: '/settings', lazy: page(pages.operations, 'SettingsPage') },
        ],
      },
      { path: '*', lazy: page(pages.states, 'NotFoundPage') },
    ],
  },
])
