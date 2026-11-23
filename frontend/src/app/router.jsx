import { createBrowserRouter, Navigate } from 'react-router'
import { AppGate, AppLayout, ProjectLayout } from './shells'
import { AuthPage, SetupPage } from '../pages/auth'
import { DashboardPage } from '../pages/dashboard'
import { ProjectsPage, ImportProjectPage, ProjectOverviewPage, EnvironmentsPage, ReleasesPage, ReleaseDetailPage, ProjectSecretsPage } from '../pages/projects'
import { DeploymentsPage, IntegrationsPage, RoutesPage, ActivityPage, SettingsPage } from '../pages/operations'
import { NotFoundPage } from '../pages/states'
import { ClustersPage } from '../pages/clusters'
import { ObservabilityPage } from '../pages/observability'

export const router = createBrowserRouter([
  {
    element: <AppGate />,
    children: [
      { path: '/setup', element: <SetupPage /> },
      { path: '/login', element: <AuthPage /> },
      {
        element: <AppLayout />,
        children: [
          { index: true, element: <Navigate to="/dashboard" replace /> },
          { path: '/dashboard', element: <DashboardPage /> },
          { path: '/projects', element: <ProjectsPage /> },
          { path: '/projects/import', element: <ImportProjectPage /> },
          {
            path: '/projects/:projectId',
            element: <ProjectLayout />,
            children: [
              { index: true, element: <ProjectOverviewPage /> },
              { path: 'environments', element: <EnvironmentsPage /> },
              { path: 'releases', element: <ReleasesPage /> },
              { path: 'releases/:releaseId', element: <ReleaseDetailPage /> },
              { path: 'logs', element: <DeploymentsPage embedded /> },
              { path: 'routes', element: <RoutesPage embedded /> },
              { path: 'secrets', element: <ProjectSecretsPage /> },
              { path: 'settings', element: <ProjectOverviewPage settings /> },
            ],
          },
          { path: '/deployments', element: <DeploymentsPage /> },
          { path: '/clusters', element: <ClustersPage /> },
          { path: '/observability', element: <ObservabilityPage /> },
          { path: '/integrations', element: <IntegrationsPage /> },
          { path: '/routes', element: <RoutesPage /> },
          { path: '/activity', element: <ActivityPage /> },
          { path: '/settings', element: <SettingsPage /> },
        ],
      },
      { path: '*', element: <NotFoundPage /> },
    ],
  },
])
