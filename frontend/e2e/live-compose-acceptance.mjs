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
  owner: 'deplj-acceptance',
  name: 'compose-fixture',
  cloneURL: 'https://github.com/deplj-acceptance/compose-fixture.git',
}
const buildMarker = 'compose-build-secret-4f83c7d1'
const runtimeMarker = 'compose-runtime-secret-a72e019b'
if (!/^[a-f0-9]{40}$/.test(commitSha)) throw new Error('DEPLJ_ACCEPTANCE_SOURCE_SHA must be a full Git commit SHA')

const policyCases = [
  ['privileged', 'compose.privileged.yaml', 'requests privileged mode'],
  ['host-network', 'compose.host-network.yaml', 'joins the host network_mode namespace'],
  ['direct-ports', 'compose.direct-ports.yaml', 'publishes ports directly'],
  ['host-bind', 'compose.host-bind.yaml', 'uses a host bind mount'],
  ['docker-socket', 'compose.docker-socket.yaml', 'uses a host bind mount'],
  ['devices', 'compose.devices.yaml', 'uses forbidden field devices'],
  ['capabilities', 'compose.capabilities.yaml', 'uses forbidden field cap_add'],
  ['security-opt', 'compose.security-opt.yaml', 'uses forbidden field security_opt'],
  ['deploy', 'compose.deploy.yaml', 'uses forbidden field deploy'],
  ['unsafe-build', 'compose.unsafe-build.yaml', 'requests unsafe build privileges'],
  ['external-volume', 'compose.external-volume.yaml', 'resource shared-data is external'],
  ['external-network', 'compose.external-network.yaml', 'resource shared is external'],
  ['driver-options', 'compose.driver-options.yaml', 'uses forbidden driver options'],
  ['compose-secrets', 'compose.secrets.yaml', 'uses forbidden field secrets'],
  ['mutable-image', 'compose.mutable-image.yaml', 'image must be pinned by sha256 digest'],
  ['unselected-build', 'compose.unselected-build.yaml', 'has an unselected build definition'],
]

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

async function waitForRelease(id, timeout = 300_000) {
  const deadline = Date.now() + timeout
  let detail
  while (Date.now() < deadline) {
    detail = await api(`/releases/${id}`)
    if (['active', 'failed', 'canceled'].includes(detail.release?.status)) return detail
    await page.waitForTimeout(1_000)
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

let csrf
const activeProjects = new Map()

async function createProject({ name, slug, file, buildServices }) {
  const project = await api('/projects', {
    method: 'POST',
    csrf,
    body: {
      name,
      slug,
      description: 'Disposable Compose policy and runtime acceptance',
      repository: {
        provider: 'github',
        owner: source.owner,
        name: source.name,
        clone_url: source.cloneURL,
        default_branch: 'main',
        private: false,
      },
      source_strategy: {
        kind: 'compose',
        file,
        profiles: [],
        build_services: buildServices,
        routed_services: [{ service: 'web', port: 8080 }],
      },
    },
  })
  activeProjects.set(project.id, project)
  return project
}

async function createEnvironment(projectId, destinationId) {
  return api(`/projects/${projectId}/environments`, {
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
      resource_limits: { memory: '384m', cpus: 1, pids_limit: 128 },
      docker_destination_id: destinationId,
    },
  })
}

async function releaseProject(projectId, environmentId) {
  return api(`/projects/${projectId}/releases`, {
    method: 'POST',
    csrf,
    body: {
      environment_id: environmentId,
      commit_sha: commitSha,
      ref_name: 'main',
      actor: 'acceptance',
      trigger_kind: 'manual',
    },
  })
}

async function deleteProject(project) {
  const cleanup = await api(`/projects/${project.id}`, { method: 'DELETE', csrf })
  const job = await waitForJob(cleanup.job_id)
  assert.equal(job.status, 'succeeded', `cleanup failed for ${project.slug}`)
  activeProjects.delete(project.id)
  return cleanup.job_id
}

async function addSecret(projectId, environmentId, secret) {
  const created = await api('/secrets', {
    method: 'POST',
    csrf,
    body: { scope_type: 'project', scope_id: projectId, name: secret.name, value: secret.value },
  })
  await api(`/environments/${environmentId}/secrets`, {
    method: 'POST',
    csrf,
    body: { secret_id: created.id, runtime_name: secret.runtimeName, use_at_build: secret.useAtBuild },
  })
}

try {
  await page.goto('/login')
  await page.getByLabel('Username').fill(username)
  await page.getByLabel('Password').fill(password)
  await page.getByRole('button', { name: 'Sign in' }).click()
  await page.getByRole('heading', { name: 'Know what is running before you change it.' }).waitFor()
  csrf = (await api('/auth/me')).csrf_token

  const staleProjects = (await api('/projects')).items.filter((item) => item.slug?.startsWith('compose-acceptance-'))
  for (const stale of staleProjects) {
    const cleanup = await api(`/projects/${stale.id}`, { method: 'DELETE', csrf })
    const job = await waitForJob(cleanup.job_id)
    assert.equal(job.status, 'succeeded', `stale project cleanup failed for ${stale.slug}`)
  }

  const destination = (await api('/docker-destinations')).items.find((item) => item.context_name === contextName)
  if (!destination || destination.status !== 'connected') throw new Error(`connected destination ${contextName} was not found`)

  const rejected = []
  for (const [name, file, expected] of policyCases) {
    const project = await createProject({
      name: `Compose policy ${name}`,
      slug: `compose-acceptance-${name}`,
      file,
      buildServices: ['web'],
    })
    const environment = await createEnvironment(project.id, destination.id)
    const release = await releaseProject(project.id, environment.id)
    const detail = await waitForRelease(release.id)
    assert.equal(detail.release?.status, 'failed', `${name} policy fixture was not rejected`)
    const eventText = JSON.stringify({ job_events: detail.job_events, events: detail.events })
    assert.ok(eventText.includes(expected), `${name} did not fail for the expected policy reason: ${eventText}`)
    const deployment = (await api('/deployments')).items.find((item) => item.release_id === release.id)
    assert.notEqual(deployment?.active, true, `${name} policy fixture became active`)
    if (deployment) {
      const deploymentDetail = await api(`/deployments/${deployment.id}`)
      assert.equal(deploymentDetail.services.length, 0, `${name} policy fixture leased a routed service`)
    }
    await deleteProject(project)
    rejected.push(name)
  }

  const project = await createProject({
    name: 'Compose acceptance application',
    slug: `compose-acceptance-safe-${commitSha.slice(0, 8)}`,
    file: 'compose.yaml',
    buildServices: ['web', 'worker'],
  })
  const environment = await createEnvironment(project.id, destination.id)
  await addSecret(project.id, environment.id, { name: 'build_marker', runtimeName: 'BUILD_MARKER', value: buildMarker, useAtBuild: true })
  await addSecret(project.id, environment.id, { name: 'runtime_marker', runtimeName: 'ACCEPTANCE_TOKEN', value: runtimeMarker, useAtBuild: false })
  const release = await releaseProject(project.id, environment.id)
  const detail = await waitForRelease(release.id, 900_000)
  const lastEvent = [...(detail.job_events || []), ...(detail.events || [])].at(-1)
  if (detail.release?.status !== 'active') throw new Error(`Compose release failed: ${lastEvent?.message || detail.release?.status}`)
  assert.equal(detail.release.commit_sha, commitSha)
  const eventText = JSON.stringify({ job_events: detail.job_events, events: detail.events })
  assert.equal(eventText.includes(buildMarker), false, 'Compose build secret leaked through release events')

  const deployment = (await api('/deployments')).items.find((item) => item.release_id === release.id)
  assert.ok(deployment?.active, 'Compose deployment is not active')
  assert.equal(deployment.engine, 'compose')
  assert.equal(deployment.docker_destination_id, destination.id)
  const deploymentDetail = await api(`/deployments/${deployment.id}`)
  const service = deploymentDetail.services.find((item) => item.name === 'web')
  assert.ok(service?.host_port, 'Compose web service has no managed port')
  assert.ok(
    deploymentDetail.health_checks.some((check) => check.status === 'healthy' && check.status_code >= 200 && check.status_code < 400),
    'Compose deployment has no successful HTTP readiness observation',
  )

  let logs
  const logDeadline = Date.now() + 60_000
  while (Date.now() < logDeadline) {
    logs = await api(`/deployments/${deployment.id}/logs?tail=100`)
    if (logs.items?.some((item) => item.source === 'web' && item.logs.includes('compose web ready'))
      && logs.items?.some((item) => item.source === 'worker' && item.logs.includes('compose worker ready'))) break
    await page.waitForTimeout(1_000)
  }
  assert.deepEqual(logs.items.map((item) => item.source).sort(), ['web', 'worker'])
  assert.equal(JSON.stringify(logs).includes(runtimeMarker), false, 'Compose runtime secret leaked through terminal logs')
  assert.equal(JSON.stringify(logs).includes('[REDACTED]'), true, 'Compose terminal logs did not visibly redact the runtime secret')
  assert.equal(logs.items.every((item) => item.available), true, 'one or more Compose terminal streams are unavailable')

  const cleanupJob = await deleteProject(project)
  console.log(JSON.stringify({
    commit_sha: commitSha,
    rejected_policy_cases: rejected,
    policy_case_count: rejected.length,
    release_id: release.id,
    status: detail.release.status,
    destination: destination.name,
    runtime_name: deployment.runtime_name,
    managed_port: service.host_port,
    terminal_sources: logs.items.map((item) => item.source).sort(),
    build_secret_absent_from_events: true,
    runtime_log_redacted: true,
    cleanup_job: cleanupJob,
  }, null, 2))
} finally {
  for (const project of [...activeProjects.values()]) {
    if (!csrf) break
    try {
      await deleteProject(project)
    } catch (error) {
      console.error(`cleanup required for project ${project.id}: ${error.message}`)
    }
  }
  await browser.close()
}
