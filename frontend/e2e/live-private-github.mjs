import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { chromium } from '@playwright/test'

const required = ['DEPLJ_ACCEPTANCE_BASE_URL', 'DEPLJ_ACCEPTANCE_CONTEXT', 'DEPLJ_ACCEPTANCE_GITHUB_TOKEN']
for (const name of required) if (!process.env[name]) throw new Error(`${name} is required`)

const baseURL = process.env.DEPLJ_ACCEPTANCE_BASE_URL.replace(/\/$/, '')
const contextName = process.env.DEPLJ_ACCEPTANCE_CONTEXT
const token = process.env.DEPLJ_ACCEPTANCE_GITHUB_TOKEN
const commitSha = (process.env.DEPLJ_ACCEPTANCE_PRIVATE_SHA || '5cb58b5edf961e0f53f8ef5f4e5256eeb836682e').toLowerCase()
const username = process.env.DEPLJ_ACCEPTANCE_USERNAME || 'acceptance-owner'
const password = process.env.DEPLJ_ACCEPTANCE_PASSWORD || 'acceptance-only correct horse battery staple'
const controlPlane = process.env.DEPLJ_ACCEPTANCE_CONTROL_PLANE || 'deplj-acceptance-deplj-1'
const slug = `private-github-${commitSha.slice(0, 8)}`
if (!/^[a-f0-9]{40}$/.test(commitSha)) throw new Error('Private source SHA must be a full Git commit SHA')

const browser = await chromium.launch()
const page = await browser.newPage({ baseURL })
page.setDefaultTimeout(15_000)

async function api(path, { method = 'GET', body, csrf } = {}) {
  return page.evaluate(async ({ path, method, body, csrf }) => {
    const response = await fetch(`/api${path}`, {
      method,
      credentials: 'same-origin',
      headers: { ...(body ? { 'content-type': 'application/json' } : {}), ...(csrf ? { 'x-csrf-token': csrf } : {}) },
      body: body ? JSON.stringify(body) : undefined,
    })
    const payload = response.status === 204 ? null : await response.json().catch(() => ({}))
    if (!response.ok) throw new Error(`${method} ${path}: ${payload?.error?.message || response.status}`)
    return payload
  }, { path, method, body, csrf })
}

async function waitForRelease(id, timeout = 900_000) {
  const deadline = Date.now() + timeout
  while (Date.now() < deadline) {
    const detail = await api(`/releases/${id}`)
    if (['active', 'failed', 'canceled'].includes(detail.release?.status)) return detail
    await page.waitForTimeout(2_000)
  }
  throw new Error(`release ${id} timed out`)
}

async function waitForJob(id, timeout = 180_000) {
  const deadline = Date.now() + timeout
  while (Date.now() < deadline) {
    const job = (await api('/jobs')).items.find((item) => item.id === id)
    if (job && ['succeeded', 'failed', 'canceled'].includes(job.status)) return job
    await page.waitForTimeout(1_000)
  }
  throw new Error(`job ${id} timed out`)
}

function assertTokenAbsent(label, value) {
  assert.equal(String(value).includes(token), false, `${label} contained the GitHub credential`)
}

let project
let integrationId
let csrf
try {
  await page.goto('/login')
  await page.getByLabel('Username').fill(username)
  await page.getByLabel('Password').fill(password)
  await page.getByRole('button', { name: 'Sign in' }).click()
  await page.getByRole('heading', { name: 'Know what is running before you change it.' }).waitFor()
  csrf = (await api('/auth/me')).csrf_token

  for (const stale of (await api('/projects')).items.filter((item) => item.slug === slug)) {
    const cleanup = await api(`/projects/${stale.id}`, { method: 'DELETE', csrf })
    assert.equal((await waitForJob(cleanup.job_id)).status, 'succeeded')
  }
  for (const stale of (await api('/integrations')).items.filter((item) => item.name === 'Private GitHub acceptance')) {
    await api(`/integrations/${stale.id}`, { method: 'DELETE', csrf })
  }

  const integration = await api('/integrations', {
    method: 'POST', csrf,
    body: { kind: 'github', name: 'Private GitHub acceptance', base_url: 'https://api.github.com', config: {}, credential: token },
  })
  integrationId = integration.id
  const probe = await api(`/integrations/${integrationId}/test`, { method: 'POST', csrf })
  assert.equal(probe.status, 'connected')

  const destination = (await api('/docker-destinations')).items.find((item) => item.context_name === contextName)
  assert.equal(destination?.status, 'connected')
  project = await api('/projects', {
    method: 'POST', csrf,
    body: {
      name: 'Private GitHub acceptance', slug, description: 'Disposable private-source credential isolation gate',
      repository: { provider: 'github', owner: 'archways404', name: 'homelab-demo-app', clone_url: 'https://github.com/archways404/homelab-demo-app.git', default_branch: 'main', private: true, integration_id: integrationId },
      source_strategy: { kind: 'dockerfile', context: '.', dockerfile: 'Dockerfile', target: null, build_args: [], runtime_port: 8080 },
    },
  })
  const environment = await api(`/projects/${project.id}/environments`, {
    method: 'POST', csrf,
    body: { name: 'Acceptance', slug: 'acceptance', branch_pattern: 'main', trigger_mode: 'manual', auto_deploy: true, approval_required: false, preview_policy: 'candidate', health_path: '/health', readiness_timeout_seconds: 180, retention_count: 2, resource_limits: { memory: '512m', cpus: 1, pids_limit: 128 }, docker_destination_id: destination.id },
  })
  const release = await api(`/projects/${project.id}/releases`, {
    method: 'POST', csrf,
    body: { environment_id: environment.id, commit_sha: commitSha, ref_name: 'main', actor: 'private-source-acceptance', trigger_kind: 'manual' },
  })
  const detail = await waitForRelease(release.id)
  if (detail.release?.status !== 'active') {
    const lastEvent = [...(detail.job_events || []), ...(detail.events || [])].at(-1)
    throw new Error(`private release failed: ${lastEvent?.message || detail.release?.status}`)
  }

  const deployment = (await api('/deployments')).items.find((item) => item.release_id === release.id)
  assert.ok(deployment?.active)
  const deploymentDetail = await api(`/deployments/${deployment.id}`)
  assert.ok(deploymentDetail.health_checks.some((check) => check.status === 'healthy'))

  const gitConfig = execFileSync('docker', ['exec', controlPlane, 'cat', `/var/lib/deplj/workspaces/${release.id}/source/.git/config`], { encoding: 'utf8' })
  assertTokenAbsent('checkout Git config', gitConfig)
  assert.doesNotMatch(gitConfig, /authorization|extraheader/i)
  const processArgs = execFileSync('docker', ['top', controlPlane], { encoding: 'utf8' })
  assertTokenAbsent('control-plane process arguments', processArgs)
  const controlPlaneLogs = execFileSync('docker', ['logs', controlPlane], { encoding: 'utf8' })
  assertTokenAbsent('control-plane logs', controlPlaneLogs)

  const evidence = {
    release: detail,
    integrations: await api('/integrations'),
    projects: await api('/projects'),
    audit: await api('/audit'),
    deployment_logs: await api(`/deployments/${deployment.id}/logs?tail=500`),
    browser_storage: await page.evaluate(() => ({ local: { ...localStorage }, session: { ...sessionStorage } })),
  }
  assertTokenAbsent('API, audit, runtime, or browser evidence', JSON.stringify(evidence))

  const cleanup = await api(`/projects/${project.id}`, { method: 'DELETE', csrf })
  assert.equal((await waitForJob(cleanup.job_id)).status, 'succeeded')
  project = null
  await api(`/integrations/${integrationId}`, { method: 'DELETE', csrf })
  integrationId = null

  console.log(JSON.stringify({ commit_sha: commitSha, private_repository: true, release_active: true, git_config_clean: true, process_arguments_clean: true, events_and_logs_clean: true, integration_removed: true, cleanup_job: cleanup.job_id }, null, 2))
} finally {
  if (project && csrf) {
    try { const cleanup = await api(`/projects/${project.id}`, { method: 'DELETE', csrf }); await waitForJob(cleanup.job_id) } catch (error) { console.error(`project cleanup required: ${error.message}`) }
  }
  if (integrationId && csrf) {
    try { await api(`/integrations/${integrationId}`, { method: 'DELETE', csrf }) } catch (error) { console.error(`integration cleanup required: ${error.message}`) }
  }
  await browser.close()
}
