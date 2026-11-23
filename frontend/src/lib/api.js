let csrfToken = null

export function setCsrfToken(value) {
  csrfToken = value
}

export async function api(path, options = {}) {
  const method = options.method || (options.body ? 'POST' : 'GET')
  const headers = new Headers(options.headers)
  if (options.body && !(options.body instanceof FormData)) headers.set('Content-Type', 'application/json')
  if (!['GET', 'HEAD', 'OPTIONS'].includes(method) && csrfToken) headers.set('x-csrf-token', csrfToken)
  const response = await fetch(`/api${path}`, {
    ...options,
    method,
    headers,
    credentials: 'same-origin',
    body: options.body && !(options.body instanceof FormData) && typeof options.body !== 'string' ? JSON.stringify(options.body) : options.body,
  })
  if (response.status === 204) return null
  const data = await response.json().catch(() => ({}))
  if (!response.ok) {
    const error = new Error(data.error?.message || `Request failed with status ${response.status}`)
    error.code = data.error?.code
    error.status = response.status
    throw error
  }
  return data
}

export const queries = {
  dashboard: () => api('/dashboard'),
  projects: () => api('/projects'),
  project: (id) => api(`/projects/${id}`),
  environments: (id) => api(`/projects/${id}/environments`),
  allEnvironments: () => api('/environments'),
  releases: (id) => api(`/projects/${id}/releases`),
  release: (id) => api(`/releases/${id}`),
  integrations: () => api('/integrations'),
  routes: () => api('/routes'),
  deployments: () => api('/deployments'),
  deployment: (id) => api(`/deployments/${id}`),
  deploymentLogs: (id, tail = 300) => api(`/deployments/${id}/logs?tail=${tail}`),
  environmentSecrets: (id) => api(`/environments/${id}/secrets`),
  secrets: () => api('/secrets'),
  jobs: () => api('/jobs'),
  audit: () => api('/audit'),
  diagnostics: () => api('/diagnostics'),
  clusters: () => api('/clusters'),
  clusterOverview: (id, namespace = 'all') => api(`/clusters/${id}/overview?namespace=${encodeURIComponent(namespace)}`),
  observability: () => api('/observability'),
  traffic: () => api('/traffic'),
  console: (projectId) => api(`/console?tail=250${projectId ? `&project_id=${encodeURIComponent(projectId)}` : ''}`),
  applicationPlan: (manifest) => api('/applications/plan', { method: 'POST', body: { manifest } }),
}
