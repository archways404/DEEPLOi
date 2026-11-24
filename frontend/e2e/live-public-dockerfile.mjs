import assert from 'node:assert/strict'
import { chromium } from '@playwright/test'

const required = ['DEPLJ_ACCEPTANCE_BASE_URL', 'DEPLJ_ACCEPTANCE_CONTEXT', 'DEPLJ_ACCEPTANCE_SOURCE_SHA']
for (const name of required) {
  if (!process.env[name]) throw new Error(`${name} is required`)
}

const baseURL = process.env.DEPLJ_ACCEPTANCE_BASE_URL.replace(/\/$/, '')
const contextName = process.env.DEPLJ_ACCEPTANCE_CONTEXT
const commitSha = process.env.DEPLJ_ACCEPTANCE_SOURCE_SHA.toLowerCase()
const username = process.env.DEPLJ_ACCEPTANCE_USERNAME || 'acceptance-owner'
const password = process.env.DEPLJ_ACCEPTANCE_PASSWORD || 'acceptance-only correct horse battery staple'
const source = {
  owner: 'nickovivar',
  name: 'simple-health-endpoint',
  cloneURL: 'https://github.com/nickovivar/simple-health-endpoint.git',
}
const buildMarker = 'RUN npm install'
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

async function waitForRelease(id, timeout = 900_000) {
  const deadline = Date.now() + timeout
  let detail
  while (Date.now() < deadline) {
    detail = await api(`/releases/${id}`)
    if (['active', 'failed', 'canceled'].includes(detail.release?.status)) return detail
    await page.waitForTimeout(2_000)
  }
  throw new Error(`release ${id} did not finish within ${timeout / 1000}s`)
}

async function waitForJob(id, timeout = 180_000) {
  const deadline = Date.now() + timeout
  while (Date.now() < deadline) {
    const job = (await api('/jobs')).items.find((item) => item.id === id)
    if (job && ['succeeded', 'failed', 'canceled'].includes(job.status)) return job
    await page.waitForTimeout(1_000)
  }
  throw new Error(`job ${id} did not finish within ${timeout / 1000}s`)
}

let project
let csrf
try {
  await page.goto('/login')
  await page.getByLabel('Username').fill(username)
  await page.getByLabel('Password').fill(password)
  await page.getByRole('button', { name: 'Sign in' }).click()
  await page.getByRole('heading', { name: 'Know what is running before you change it.' }).waitFor()
  csrf = (await api('/auth/me')).csrf_token

  const staleProjects = (await api('/projects')).items.filter((item) => item.slug?.startsWith('public-dockerfile-'))
  for (const stale of staleProjects) {
    const cleanup = await api(`/projects/${stale.id}`, { method: 'DELETE', csrf })
    const cleanupJob = await waitForJob(cleanup.job_id)
    if (cleanupJob.status !== 'succeeded') throw new Error(`stale project cleanup failed for ${stale.id}`)
  }

  const destinations = await api('/docker-destinations')
  const destination = destinations.items.find((item) => item.context_name === contextName)
  if (!destination || destination.status !== 'connected') throw new Error(`connected destination ${contextName} was not found`)

  project = await api('/projects', {
    method: 'POST',
    csrf,
    body: {
      name: 'Public Dockerfile acceptance',
      slug: `public-dockerfile-${commitSha.slice(0, 8)}`,
      description: 'Disposable exact-SHA public source build acceptance',
      repository: {
        provider: 'github',
        owner: source.owner,
        name: source.name,
        clone_url: source.cloneURL,
        default_branch: 'main',
        private: false,
      },
      source_strategy: {
        kind: 'dockerfile',
        context: '.',
        dockerfile: 'Dockerfile',
        target: null,
        build_args: [],
        runtime_port: 3000,
      },
    },
  })

  const environment = await api(`/projects/${project.id}/environments`, {
    method: 'POST',
    csrf,
    body: {
      name: 'Acceptance',
      slug: 'acceptance',
      branch_pattern: 'main',
      trigger_mode: 'manual',
      auto_deploy: true,
      approval_required: false,
      preview_policy: 'candidate',
      health_path: '/health',
      readiness_timeout_seconds: 180,
      retention_count: 2,
      resource_limits: { memory: '768m', cpus: 1.5, pids_limit: 256 },
      docker_destination_id: destination.id,
    },
  })

  for (const secret of [
    { name: 'application_port', runtime_name: 'PORT', value: '3000', use_at_build: false },
    { name: 'source_build_marker', runtime_name: 'SOURCE_BUILD_MARKER', value: buildMarker, use_at_build: true },
  ]) {
    const created = await api('/secrets', {
      method: 'POST',
      csrf,
      body: { scope_type: 'project', scope_id: project.id, name: secret.name, value: secret.value },
    })
    await api(`/environments/${environment.id}/secrets`, {
      method: 'POST',
      csrf,
      body: { secret_id: created.id, runtime_name: secret.runtime_name, use_at_build: secret.use_at_build },
    })
  }

  const release = await api(`/projects/${project.id}/releases`, {
    method: 'POST',
    csrf,
    body: {
      environment_id: environment.id,
      commit_sha: commitSha,
      ref_name: 'main',
      actor: 'acceptance',
      trigger_kind: 'manual',
    },
  })
  const detail = await waitForRelease(release.id)
  const lastEvent = [...(detail.job_events || []), ...(detail.events || [])].at(-1)
  if (detail.release?.status !== 'active') throw new Error(`source release failed: ${lastEvent?.message || detail.release?.status}`)
  assert.equal(detail.release.commit_sha, commitSha)
  const eventText = JSON.stringify({ job_events: detail.job_events, events: detail.events })
  assert.equal(eventText.includes(buildMarker), false, 'build secret leaked through release events')
  assert.equal(eventText.includes('[REDACTED]'), true, 'compiler output did not visibly redact the build marker')

  const deployment = (await api('/deployments')).items.find((item) => item.release_id === release.id)
  assert.ok(deployment?.active, 'source-built deployment is not active')
  assert.equal(deployment.docker_destination_id, destination.id)
  const deploymentDetail = await api(`/deployments/${deployment.id}`)
  const service = deploymentDetail.services.find((item) => item.name === 'app')
  assert.ok(service?.host_port, 'source-built deployment has no managed service port')
  assert.ok(
    deploymentDetail.health_checks.some((check) => check.status === 'healthy' && check.status_code >= 200 && check.status_code < 400),
    'source-built deployment has no successful HTTP readiness observation',
  )

  const cleanup = await api(`/projects/${project.id}`, { method: 'DELETE', csrf })
  const cleanupJob = await waitForJob(cleanup.job_id)
  assert.equal(cleanupJob.status, 'succeeded')
  project = null

  console.log(JSON.stringify({
    commit_sha: commitSha,
    release_id: release.id,
    status: detail.release.status,
    destination: destination.name,
    runtime_name: deployment.runtime_name,
    service_port: service.host_port,
    build_event_redacted: true,
    cleanup_job: cleanup.job_id,
  }, null, 2))
} finally {
  if (project && csrf) {
    try {
      const cleanup = await api(`/projects/${project.id}`, { method: 'DELETE', csrf })
      const cleanupJob = await waitForJob(cleanup.job_id)
      if (cleanupJob.status !== 'succeeded') console.error(`cleanup failed for project ${project.id}`)
    } catch (error) {
      console.error(`cleanup required for project ${project.id}: ${error.message}`)
    }
  }
  await browser.close()
}
