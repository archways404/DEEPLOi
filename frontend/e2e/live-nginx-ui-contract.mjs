import assert from 'node:assert/strict'
import { execFileSync, spawnSync } from 'node:child_process'
import http from 'node:http'
import { fileURLToPath } from 'node:url'
import { chromium } from '@playwright/test'

const required = ['DEPLJ_ACCEPTANCE_BASE_URL', 'DEPLJ_ACCEPTANCE_CONTEXT', 'DEPLJ_ACCEPTANCE_SOURCE_SHA', 'DEPLJ_NGINX_UI_TOKEN']
for (const name of required) {
  if (!process.env[name]) throw new Error(`${name} is required`)
}

const baseURL = process.env.DEPLJ_ACCEPTANCE_BASE_URL.replace(/\/$/, '')
const contextName = process.env.DEPLJ_ACCEPTANCE_CONTEXT
const commitSha = process.env.DEPLJ_ACCEPTANCE_SOURCE_SHA.toLowerCase()
const nginxBaseURL = (process.env.DEPLJ_NGINX_UI_BASE_URL || 'http://127.0.0.1:8087').replace(/\/$/, '')
const nginxInternalURL = process.env.DEPLJ_NGINX_UI_INTERNAL_URL || 'http://nginx-ui-contract:9000'
const nginxToken = process.env.DEPLJ_NGINX_UI_TOKEN
const username = process.env.DEPLJ_ACCEPTANCE_USERNAME || 'acceptance-owner'
const password = process.env.DEPLJ_ACCEPTANCE_PASSWORD || 'acceptance-only correct horse battery staple'
const routeDomain = 'deplj-contract.test'
const source = {
  owner: 'nickovivar',
  name: 'simple-health-endpoint',
  cloneURL: 'https://github.com/nickovivar/simple-health-endpoint.git',
}
const repoRoot = fileURLToPath(new URL('../..', import.meta.url))
const labRoot = fileURLToPath(new URL('../../deploy/lab', import.meta.url))
const composeArgs = ['compose', '--project-directory', labRoot, '--env-file', `${labRoot}/.lab.env`, '-f', `${labRoot}/compose.yaml`, '--profile', 'nginx-contract']
if (!/^[a-f0-9]{40}$/.test(commitSha)) throw new Error('DEPLJ_ACCEPTANCE_SOURCE_SHA must be a full Git commit SHA')

const browser = await chromium.launch()
const page = await browser.newPage({ baseURL })
page.setDefaultTimeout(15_000)

async function api(path, { method = 'GET', body, csrf } = {}) {
  return page.evaluate(async ({ path, method, body, csrf }) => {
    const response = await fetch(`/api${path}`, {
      method,
      credentials: 'same-origin',
      headers: {
        ...(body ? { 'content-type': 'application/json' } : {}),
        ...(csrf ? { 'x-csrf-token': csrf } : {}),
      },
      body: body ? JSON.stringify(body) : undefined,
    })
    const payload = await response.json().catch(() => ({}))
    if (!response.ok) throw new Error(`${method} ${path}: ${payload.error?.message || response.status}`)
    return payload
  }, { path, method, body, csrf })
}

async function nginx(path, { method = 'GET', body, expected = [200] } = {}) {
  const response = await fetch(`${nginxBaseURL}/api${path}`, {
    method,
    headers: {
      authorization: `Bearer ${nginxToken}`,
      accept: 'application/json',
      ...(body ? { 'content-type': 'application/json' } : {}),
    },
    body: body ? JSON.stringify(body) : undefined,
  })
  const payload = await response.json().catch(() => ({}))
  if (!expected.includes(response.status)) throw new Error(`${method} Nginx UI ${path}: ${payload.message || response.status}`)
  return { status: response.status, payload }
}

async function waitForRelease(id, timeout = 900_000) {
  const deadline = Date.now() + timeout
  let detail
  while (Date.now() < deadline) {
    detail = await api(`/releases/${id}`)
    if (['active', 'failed', 'canceled'].includes(detail.release?.status)) return detail
    await page.waitForTimeout(1_500)
  }
  throw new Error(`release ${id} did not finish within ${timeout / 1000}s`)
}

async function waitForJob(id, timeout = 180_000) {
  const deadline = Date.now() + timeout
  while (Date.now() < deadline) {
    const job = (await api('/jobs')).items.find((item) => item.id === id)
    if (job && ['succeeded', 'failed', 'canceled'].includes(job.status)) return job
    await page.waitForTimeout(750)
  }
  throw new Error(`job ${id} did not finish within ${timeout / 1000}s`)
}

function routedRequest(path) {
  return new Promise((resolve, reject) => {
    const request = http.request('http://127.0.0.1:8088' + path, { headers: { host: routeDomain } }, (response) => {
      let body = ''
      response.setEncoding('utf8')
      response.on('data', (chunk) => { body += chunk })
      response.on('end', () => resolve({ status: response.statusCode, body }))
    })
    request.on('error', reject)
    request.end()
  })
}

async function waitForRoutedRequest(path, timeout = 30_000) {
  const deadline = Date.now() + timeout
  let lastError
  while (Date.now() < deadline) {
    try {
      const response = await routedRequest(path)
      if (response.status >= 200 && response.status < 400) return response
      lastError = new Error(`routed request returned ${response.status}`)
    } catch (error) {
      lastError = error
    }
    await page.waitForTimeout(750)
  }
  throw lastError || new Error(`routed request did not become ready within ${timeout / 1000}s`)
}

function containerCommand(...args) {
  return execFileSync('docker', [...composeArgs, 'exec', '-T', 'nginx-ui-contract', ...args], { cwd: repoRoot, encoding: 'utf8' })
}

let project
let routeId
let csrf
try {
  await page.goto('/login')
  await page.getByLabel('Username').fill(username)
  await page.getByLabel('Password').fill(password)
  await page.getByRole('button', { name: 'Sign in' }).click()
  await page.getByRole('heading', { name: 'Know what is running before you change it.' }).waitFor()
  csrf = (await api('/auth/me')).csrf_token

  const staleProjects = (await api('/projects')).items.filter((item) => item.slug?.startsWith('nginx-contract-'))
  for (const stale of staleProjects) {
    const staleRoutes = (await api('/routes')).items.filter((item) => item.project_name === stale.name)
    for (const route of staleRoutes) await api(`/routes/${route.id}`, { method: 'DELETE', csrf })
    const cleanup = await api(`/projects/${stale.id}`, { method: 'DELETE', csrf })
    assert.equal((await waitForJob(cleanup.job_id)).status, 'succeeded')
  }

  const integration = await api('/integrations', {
    method: 'POST',
    csrf,
    body: { id: 'nginx-ui-contract-acceptance', kind: 'nginx_ui', name: 'Nginx UI contract v3.0.3', base_url: nginxInternalURL, credential: nginxToken, config: { version: '3.0.3' } },
  })
  const probe = await api(`/integrations/${integration.id}/test`, { method: 'POST', csrf })
  assert.equal(probe.status, 'connected')
  assert.ok(probe.probe.capabilities.includes('ingress:reconcile'))

  const destination = (await api('/docker-destinations')).items.find((item) => item.context_name === contextName)
  if (!destination || destination.status !== 'connected') throw new Error(`connected destination ${contextName} was not found`)
  project = await api('/projects', {
    method: 'POST',
    csrf,
    body: {
      name: 'Nginx contract acceptance',
      slug: `nginx-contract-${commitSha.slice(0, 8)}`,
      description: 'Disposable Nginx UI ingress lifecycle acceptance',
      repository: { provider: 'github', owner: source.owner, name: source.name, clone_url: source.cloneURL, default_branch: 'main', private: false },
      source_strategy: { kind: 'dockerfile', context: '.', dockerfile: 'Dockerfile', target: null, build_args: [], runtime_port: 3000 },
    },
  })
  const environment = await api(`/projects/${project.id}/environments`, {
    method: 'POST',
    csrf,
    body: { name: 'Acceptance', slug: 'acceptance', branch_pattern: 'main', trigger_mode: 'manual', auto_deploy: true, approval_required: false, preview_policy: 'candidate', health_path: '/health', readiness_timeout_seconds: 180, retention_count: 2, resource_limits: { memory: '512m', cpus: 1, pids_limit: 128 }, docker_destination_id: destination.id },
  })
  const port = await api('/secrets', { method: 'POST', csrf, body: { scope_type: 'project', scope_id: project.id, name: 'application_port', value: '3000' } })
  await api(`/environments/${environment.id}/secrets`, { method: 'POST', csrf, body: { secret_id: port.id, runtime_name: 'PORT', use_at_build: false } })
  const release = await api(`/projects/${project.id}/releases`, { method: 'POST', csrf, body: { environment_id: environment.id, commit_sha: commitSha, ref_name: 'main', actor: 'acceptance', trigger_kind: 'manual' } })
  const detail = await waitForRelease(release.id)
  if (detail.release?.status !== 'active') throw new Error(`source release failed: ${detail.release?.status}`)

  const route = await api('/routes', {
    method: 'POST',
    csrf,
    body: { environment_id: environment.id, service_name: 'app', domain: routeDomain, path: '/', tls_mode: 'none', dns_mode: 'none', protection_mode: 'public', allowed_groups: [] },
  })
  routeId = route.id
  const preview = await api(`/routes/${routeId}/preview`, { method: 'POST', csrf })
  assert.equal(preview.items.length, 1)
  assert.equal(preview.items[0].changed, true)
  assert.ok(preview.items[0].rendered.site_content.includes(routeDomain))

  const applied = await api(`/routes/${routeId}/reconcile`, { method: 'POST', csrf })
  assert.equal(applied.items[0].phase, 'Ready')
  assert.equal(applied.items[0].generation, applied.items[0].observed_generation)
  const ingressName = applied.items[0].ingress_name
  assert.match(ingressName, /^deplj-[a-f0-9]{16}$/)
  const observed = (await nginx(`/ingresses/${ingressName}`)).payload
  assert.equal(observed.owner, 'deplj')
  assert.equal(observed.external_id, `deplj-domain:${routeDomain}`)
  assert.equal(observed.status.phase, 'Ready')
  const firstGeneration = observed.generation
  const routed = await waitForRoutedRequest('/health')

  await api('/routes', { method: 'POST', csrf, body: { id: routeId, environment_id: environment.id, service_name: 'app', domain: routeDomain, path: '/health', tls_mode: 'none', dns_mode: 'none', protection_mode: 'public', allowed_groups: [] } })
  const updated = await api(`/routes/${routeId}/reconcile`, { method: 'POST', csrf })
  assert.equal(updated.items[0].phase, 'Ready')
  const updatedIngress = (await nginx(`/ingresses/${ingressName}`)).payload
  assert.ok(updatedIngress.generation > firstGeneration)
  assert.equal(updatedIngress.spec.routes[0].path_prefix, '/health')

  const sitePath = updatedIngress.site_path
  assert.match(sitePath, /^ingress-[a-z0-9-]+$/)
  containerCommand('sh', '-c', `printf '\\n# deplj-acceptance-drift\\n' >> /etc/nginx/sites-available/${sitePath}`)
  assert.equal(spawnSync('docker', [...composeArgs, 'exec', '-T', 'nginx-ui-contract', 'grep', '-q', 'deplj-acceptance-drift', `/etc/nginx/sites-available/${sitePath}`], { cwd: repoRoot }).status, 0)
  const driftRepair = await nginx(`/ingresses/${ingressName}/reconcile?wait=30s`, { method: 'POST' })
  assert.equal(driftRepair.payload.status.phase, 'Ready')
  assert.notEqual(spawnSync('docker', [...composeArgs, 'exec', '-T', 'nginx-ui-contract', 'grep', '-q', 'deplj-acceptance-drift', `/etc/nginx/sites-available/${sitePath}`], { cwd: repoRoot }).status, 0)

  const ownership = await nginx(`/ingresses/${ingressName}?wait=30s`, { method: 'PUT', body: { owner: 'another-controller', external_id: 'conflict', labels: {}, namespace_id: 0, force: false, spec: updatedIngress.spec }, expected: [409] })
  assert.equal(ownership.status, 409)

  const evidence = JSON.stringify({ detail, routes: await api('/routes'), audit: await api('/audit') })
  assert.equal(evidence.includes(nginxToken), false, 'Nginx UI token leaked through DEPLj evidence')
  await api(`/routes/${routeId}`, { method: 'DELETE', csrf })
  routeId = null
  assert.equal((await nginx(`/ingresses/${ingressName}`, { expected: [404] })).status, 404)

  const cleanup = await api(`/projects/${project.id}`, { method: 'DELETE', csrf })
  assert.equal((await waitForJob(cleanup.job_id)).status, 'succeeded')
  project = null
  console.log(JSON.stringify({ version: '3.0.3', release_id: release.id, ingress_name: ingressName, preview: true, create: true, update: true, reload: true, owner_conflict_rejected: true, drift_repaired: true, routed_status: routed.status, delete: true, token_absent_from_evidence: true, cleanup_job: cleanup.job_id }, null, 2))
} finally {
  if (routeId && csrf) {
    try { await api(`/routes/${routeId}`, { method: 'DELETE', csrf }) } catch (error) { console.error(`route cleanup required: ${error.message}`) }
  }
  if (project && csrf) {
    try {
      const cleanup = await api(`/projects/${project.id}`, { method: 'DELETE', csrf })
      const job = await waitForJob(cleanup.job_id)
      if (job.status !== 'succeeded') console.error(`cleanup failed for project ${project.id}`)
    } catch (error) { console.error(`cleanup required for project ${project.id}: ${error.message}`) }
  }
  await browser.close()
}
