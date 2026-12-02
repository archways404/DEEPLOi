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

export async function downloadApi(path, fallbackName) {
  const headers = new Headers()
  if (csrfToken) headers.set('x-csrf-token', csrfToken)
  const response = await fetch(`/api${path}`, { method: 'POST', headers, credentials: 'same-origin' })
  if (!response.ok) {
    const data = await response.json().catch(() => ({}))
    throw new Error(data.error?.message || `Download failed with status ${response.status}`)
  }
  const disposition = response.headers.get('content-disposition') || ''
  const filename = disposition.match(/filename="([^"]+)"/)?.[1] || fallbackName
  const url = URL.createObjectURL(await response.blob())
  const link = document.createElement('a')
  link.href = url
  link.download = filename
  document.body.appendChild(link)
  link.click()
  link.remove()
  URL.revokeObjectURL(url)
  return filename
}

export const queries = {
  dashboard: () => api('/dashboard'),
  projects: () => api('/projects'),
  projectGroups: () => api('/project-groups'),
  projectGroup: (id) => api(`/project-groups/${encodeURIComponent(id)}`),
  project: (id) => api(`/projects/${id}`),
  projectXray: (id) => api(`/projects/${id}/xray`),
  projectKubernetes: (id) => api(`/projects/${id}/kubernetes`),
  environments: (id) => api(`/projects/${id}/environments`),
  allEnvironments: () => api('/environments'),
  releases: (id) => api(`/projects/${id}/releases`),
  release: (id) => api(`/releases/${id}`),
  integrations: () => api('/integrations'),
  routes: () => api('/routes'),
  deployments: () => api('/deployments'),
  deployment: (id) => api(`/deployments/${encodeURIComponent(id)}`),
  deploymentLogs: (id, tail = 300) => api(`/deployments/${encodeURIComponent(id)}/logs?tail=${tail}`),
  environmentSecrets: (id) => api(`/environments/${id}/secrets`),
  effectiveVariables: (id) => api(`/environments/${encodeURIComponent(id)}/effective-variables`),
  secrets: () => api('/secrets'),
  jobs: () => api('/jobs'),
  audit: (before = null) => api(before ? `/audit?before=${encodeURIComponent(before)}` : '/audit'),
  diagnostics: () => api('/diagnostics'),
  dockerDestinations: () => api('/docker-destinations'),
  dockerCapacity: () => api('/docker-capacity'),
  issues: () => api('/issues'),
  clusters: () => api('/clusters'),
  managedHostStatus: () => api('/managed-host/status'),
  managedHostPreflight: () => api('/managed-host/preflight'),
  clusterOverview: (id, namespace = 'all') => api(`/clusters/${id}/overview?namespace=${encodeURIComponent(namespace)}`),
  clusterPodLogs: (id, namespace, pod, tail = 300) => api(`/clusters/${encodeURIComponent(id)}/pods/${encodeURIComponent(namespace)}/${encodeURIComponent(pod)}/logs?tail=${tail}`),
  metricsServerPlan: (id) => api(`/clusters/${id}/metrics-server/plan`),
  clusterApplications: (id) => api(`/clusters/${id}/applications`),
  observability: () => api('/observability'),
  traffic: () => api('/traffic'),
  console: (projectId) => api(`/console?tail=250${projectId ? `&project_id=${encodeURIComponent(projectId)}` : ''}`),
  applicationPlan: (manifest, environmentId) => api('/applications/plan', { method: 'POST', body: { manifest, environment_id: environmentId } }),
  updateApplicationScaling: (manifest, update, environmentId) => api('/applications/scaling', { method: 'POST', body: { manifest, ...update, environment_id: environmentId } }),
  updateApplicationVariables: (manifest, update, environmentId) => api('/applications/variables', { method: 'POST', body: { manifest, ...update, environment_id: environmentId } }),
  applyApplication: (clusterId, manifest, environmentId = null, planHash) => api(`/clusters/${clusterId}/applications/apply`, { method: 'POST', body: { manifest, environment_id: environmentId, plan_hash: planHash } }),
  branchReviews: (environmentId) => api(`/environments/${environmentId}/branch-reviews`),
  prepareBranchReview: (environmentId) => api(`/environments/${environmentId}/branch-reviews`, { method: 'POST' }),
  branchReview: (environmentId, reviewId) => api(`/environments/${environmentId}/branch-reviews/${reviewId}`),
  applyBranchReview: (clusterId, environmentId, reviewId, planHash) => api(`/clusters/${clusterId}/applications/apply`, { method: 'POST', body: { environment_id: environmentId, branch_review_id: reviewId, plan_hash: planHash } }),
}
