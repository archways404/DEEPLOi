import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { chromium } from '@playwright/test'

const auth = process.env.DEPLJ_ACCEPTANCE_GITHUB_AUTH || 'pat'
if (!['pat', 'device'].includes(auth)) throw new Error('DEPLJ_ACCEPTANCE_GITHUB_AUTH must be pat or device')
const required = ['DEPLJ_ACCEPTANCE_BASE_URL']
if (auth === 'device') required.push('DEPLJ_ACCEPTANCE_PUBLISHED_IMAGE', 'DEPLJ_ACCEPTANCE_CONTROL_PLANE')
else required.push('DEPLJ_ACCEPTANCE_CONTEXT', 'DEPLJ_ACCEPTANCE_GITHUB_TOKEN')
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

const expectedImage = process.env.DEPLJ_ACCEPTANCE_PUBLISHED_IMAGE
if (auth === 'device') {
  if (!process.stdout.isTTY) throw new Error('Device authorization requires an interactive terminal on a disposable stack')
  if (!/^ghcr\.io\/archways404\/deplj@sha256:[a-f0-9]{64}$/.test(expectedImage)) {
    throw new Error('Use an immutable GHCR image digest for the published-image gate')
  }
  const runningImage = execFileSync('docker', ['inspect', '--format', '{{.Image}}', controlPlane], { encoding: 'utf8' }).trim()
  const publishedImage = execFileSync('docker', ['image', 'inspect', '--format', '{{.Id}}', expectedImage], { encoding: 'utf8' }).trim()
  assert.equal(runningImage, publishedImage, 'The running control plane must use the published image digest')
}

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
  if (token) assert.equal(String(value).includes(token), false, `${label} contained the GitHub credential`)
}

let flowId
async function connectDevice(csrf) {
  const prior = await api('/integrations')
  assert.equal(prior.github_device_enabled, true, 'The published image must advertise device sign-in')
  assert.equal(prior.items.filter((item) => item.kind === 'github').length, 0, 'Use an empty disposable workspace')
  const flow = await api('/integrations/github/device/start', { method: 'POST', csrf })
  flowId = flow.id
  assert.equal(flow.verification_uri, 'https://github.com/login/device')
  console.log(`In GitHub, open ${flow.verification_uri} and authorize the displayed code ${flow.user_code}`)
  let interval = flow.retry_after
  const expires = Date.now() + flow.expires_in * 1000
  while (Date.now() < expires) {
    await page.waitForTimeout(interval * 1000)
    const result = await api(`/integrations/github/device/${encodeURIComponent(flowId)}`, { method: 'POST', csrf })
    if (result.status === 'connected') {
      flowId = null
      const connections = (await api('/integrations')).items.filter((item) => item.kind === 'github' && item.github_oauth)
      assert.equal(connections.length, 1)
      return connections[0]
    }
    if (result.status !== 'pending') throw new Error(`Device authorization ${result.status}`)
    interval = result.retry_after
  }
  throw new Error('Device authorization expired')
}

async function restartControlPlane() {
  execFileSync('docker', ['restart', controlPlane], { encoding: 'utf8', timeout: 60_000 })
  const deadline = Date.now() + 120_000
  while (Date.now() < deadline) {
    const ready = await page.request.get('/health/ready').catch(() => null)
    if (ready?.ok()) return
    await page.waitForTimeout(1000)
  }
  throw new Error('The restarted control plane did not report readiness')
}

let project
let integrationId
let csrf
try {
  await page.goto('/login')
  await page.getByLabel('Username').fill(username)
  await page.getByLabel('Password').fill(password)
  await page.getByRole('button', { name: 'Sign in' }).click()
  await page.getByRole('heading', { name: 'Overview', exact: true }).waitFor()
  csrf = (await api('/auth/me')).csrf_token

  if (auth === 'device') {
    assert.equal((await api('/projects')).items.length, 0, 'Use an empty disposable workspace')
  } else {
    for (const stale of (await api('/projects')).items.filter((item) => item.slug === slug)) {
      const cleanup = await api(`/projects/${stale.id}`, { method: 'DELETE', csrf })
      assert.equal((await waitForJob(cleanup.job_id)).status, 'succeeded')
    }
    for (const stale of (await api('/integrations')).items.filter((item) => item.name === 'Private GitHub acceptance')) {
      await api(`/integrations/${stale.id}`, { method: 'DELETE', csrf })
    }
  }

  const integration = auth === 'device' ? await connectDevice(csrf) : await api('/integrations', {
    method: 'POST', csrf,
    body: { kind: 'github', name: 'Private GitHub acceptance', base_url: 'https://api.github.com', config: {}, credential: token },
  })
  integrationId = integration.id
  const probe = await api(`/integrations/${integrationId}/test`, { method: 'POST', csrf })
  assert.equal(probe.status, 'connected')

  const destination = contextName ? (await api('/docker-destinations')).items.find((item) => item.context_name === contextName) : null
  if (contextName) assert.equal(destination?.status, 'connected')
  project = await api('/projects', {
    method: 'POST', csrf,
    body: {
      name: 'Private GitHub acceptance', slug, description: 'Disposable private-source credential isolation gate',
      repository: { provider: 'github', owner: 'archways404', name: 'homelab-demo-app', clone_url: 'https://github.com/archways404/homelab-demo-app.git', default_branch: 'main', private: true, integration_id: integrationId },
      source_strategy: { kind: 'dockerfile', context: '.', dockerfile: 'Dockerfile', target: null, build_args: [], runtime_port: 8080 },
    },
  })
  async function deploy(name, environmentSlug) {
    const environment = await api(`/projects/${project.id}/environments`, {
      method: 'POST', csrf,
      body: { name, slug: environmentSlug, branch_pattern: 'main', trigger_mode: 'manual', auto_deploy: true, approval_required: false, preview_policy: 'candidate', health_path: '/health', readiness_timeout_seconds: 180, retention_count: 2, resource_limits: { memory: '512m', cpus: 1, pids_limit: 128 }, docker_destination_id: destination?.id },
    })
    return api(`/projects/${project.id}/releases`, {
      method: 'POST', csrf,
      body: { environment_id: environment.id, commit_sha: commitSha, ref_name: 'main', actor: 'private-source-acceptance', trigger_kind: 'manual' },
    })
  }
  const release = await deploy('Acceptance', 'acceptance')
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

  if (auth === 'device') {
    await restartControlPlane()
    assert.equal((await api(`/releases/${release.id}`)).release.status, 'active')
    assert.equal((await api('/integrations')).items.find((item) => item.id === integrationId)?.github_oauth, true)
    const second = await deploy('After restart', 'after-restart')
    const secondDetail = await waitForRelease(second.id)
    assert.equal(secondDetail.release?.status, 'active', 'Private repository should deploy again after restart')
    const secondDeployment = (await api('/deployments')).items.find((item) => item.release_id === second.id)
    assert.ok(secondDeployment?.active)
    console.log(`Published image ${expectedImage} retained the GitHub connection and deployed the private commit twice`)
  }

  const cleanup = await api(`/projects/${project.id}`, { method: 'DELETE', csrf })
  assert.equal((await waitForJob(cleanup.job_id)).status, 'succeeded')
  project = null
  await api(`/integrations/${integrationId}`, { method: 'DELETE', csrf })
  integrationId = null

  console.log(JSON.stringify({ commit_sha: commitSha, private_repository: true, auth, release_active: true, git_config_clean: true, ...(token ? { process_arguments_clean: true, events_and_logs_clean: true } : {}), restarted_and_redeployed: auth === 'device', integration_removed: true, cleanup_job: cleanup.job_id }, null, 2))
} finally {
  if (flowId && csrf) {
    try { await api(`/integrations/github/device/${encodeURIComponent(flowId)}`, { method: 'DELETE', csrf }) } catch (error) { console.error(`device flow cleanup required: ${error.message}`) }
  }
  if (project && csrf) {
    try { const cleanup = await api(`/projects/${project.id}`, { method: 'DELETE', csrf }); await waitForJob(cleanup.job_id) } catch (error) { console.error(`project cleanup required: ${error.message}`) }
  }
  if (integrationId && csrf) {
    try { await api(`/integrations/${integrationId}`, { method: 'DELETE', csrf }) } catch (error) { console.error(`integration cleanup required: ${error.message}`) }
  }
  await browser.close()
}
