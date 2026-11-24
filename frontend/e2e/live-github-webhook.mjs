import assert from 'node:assert/strict'
import { createHmac, randomUUID } from 'node:crypto'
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
const webhookSecret = 'github-webhook-acceptance-secret-72c19f4e'
const runId = randomUUID()
const delivery = (name) => `${runId}-${name}`
const source = {
  owner: 'nickovivar',
  name: 'simple-health-endpoint',
  cloneURL: 'https://github.com/nickovivar/simple-health-endpoint.git',
}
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

function payload({ fullName = `${source.owner}/${source.name}`, ref = 'refs/heads/main', after = commitSha } = {}) {
  return {
    ref,
    after,
    repository: { id: 871245019, full_name: fullName },
    sender: { login: 'acceptance-bot' },
  }
}

async function webhook(projectId, delivery, value, { secret = webhookSecret, event = 'push' } = {}) {
  const body = JSON.stringify(value)
  const signature = createHmac('sha256', secret).update(body).digest('hex')
  const response = await fetch(`${baseURL}/api/webhooks/github/${projectId}`, {
    method: 'POST',
    headers: {
      'content-type': 'application/json',
      'x-github-delivery': delivery,
      'x-github-event': event,
      'x-hub-signature-256': `sha256=${signature}`,
    },
    body,
  })
  return { status: response.status, body: await response.text() }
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

  const staleProjects = (await api('/projects')).items.filter((item) => item.slug?.startsWith('github-webhook-'))
  for (const stale of staleProjects) {
    const cleanup = await api(`/projects/${stale.id}`, { method: 'DELETE', csrf })
    const job = await waitForJob(cleanup.job_id)
    assert.equal(job.status, 'succeeded', `stale project cleanup failed for ${stale.slug}`)
  }

  const destination = (await api('/docker-destinations')).items.find((item) => item.context_name === contextName)
  if (!destination || destination.status !== 'connected') throw new Error(`connected destination ${contextName} was not found`)

  project = await api('/projects', {
    method: 'POST',
    csrf,
    body: {
      name: 'GitHub webhook acceptance',
      slug: `github-webhook-${commitSha.slice(0, 8)}`,
      description: 'Disposable signed webhook and release idempotency acceptance',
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

  const createEnvironment = (body) => api(`/projects/${project.id}/environments`, {
    method: 'POST',
    csrf,
    body: {
      name: body.name,
      slug: body.slug,
      branch_pattern: body.branch,
      trigger_mode: body.trigger,
      auto_deploy: true,
      approval_required: false,
      preview_policy: 'candidate',
      health_path: '/health',
      readiness_timeout_seconds: 180,
      retention_count: 2,
      resource_limits: { memory: '512m', cpus: 1, pids_limit: 128 },
      docker_destination_id: destination.id,
    },
  })
  await createEnvironment({ name: 'Manual', slug: 'manual', branch: 'manual', trigger: 'manual' })
  const production = await createEnvironment({ name: 'Production', slug: 'production', branch: 'main', trigger: 'push' })
  const applicationPort = await api('/secrets', {
    method: 'POST',
    csrf,
    body: { scope_type: 'project', scope_id: project.id, name: 'application_port', value: '3000' },
  })
  await api(`/environments/${production.id}/secrets`, {
    method: 'POST',
    csrf,
    body: { secret_id: applicationPort.id, runtime_name: 'PORT', use_at_build: false },
  })
  await api('/secrets', {
    method: 'POST',
    csrf,
    body: { scope_type: 'project', scope_id: project.id, name: 'github_webhook_secret', value: webhookSecret },
  })

  const initial = (await api(`/projects/${project.id}/releases`)).items
  assert.equal(initial.length, 0)

  const badSignature = await webhook(project.id, delivery('bad-signature'), payload(), { secret: 'incorrect-secret' })
  assert.equal(badSignature.status, 403)
  const wrongRepository = await webhook(project.id, delivery('wrong-repository'), payload({ fullName: 'attacker/repository' }))
  assert.equal(wrongRepository.status, 403)
  const badSha = await webhook(project.id, delivery('bad-sha'), payload({ after: 'not-a-commit' }))
  assert.equal(badSha.status, 400)

  const manual = await webhook(project.id, delivery('manual-branch'), payload({ ref: 'refs/heads/manual' }))
  assert.equal(manual.status, 202)
  const unmatched = await webhook(project.id, delivery('unmatched-branch'), payload({ ref: 'refs/heads/not-configured' }))
  assert.equal(unmatched.status, 202)
  assert.equal((await api(`/projects/${project.id}/releases`)).items.length, 0, 'manual or unmatched branch created a release')

  const mainDelivery = delivery('main')
  const [accepted, concurrentDuplicate] = await Promise.all([
    webhook(project.id, mainDelivery, payload()),
    webhook(project.id, delivery('main-concurrent-duplicate'), payload()),
  ])
  assert.equal(accepted.status, 202)
  assert.equal(concurrentDuplicate.status, 202)
  const deliveryRetry = await webhook(project.id, mainDelivery, payload())
  assert.equal(deliveryRetry.status, 200)

  const releases = (await api(`/projects/${project.id}/releases`)).items
  assert.equal(releases.length, 1, 'concurrent duplicate webhook created another release')
  const release = releases[0]
  assert.equal(release.commit_sha, commitSha)
  assert.equal(release.ref_name, 'refs/heads/main')
  assert.equal(release.trigger_kind, 'webhook')
  assert.equal(release.actor, 'acceptance-bot')

  const detail = await waitForRelease(release.id)
  const lastEvent = [...(detail.job_events || []), ...(detail.events || [])].at(-1)
  if (detail.release?.status !== 'active') throw new Error(`webhook release failed: ${lastEvent?.message || detail.release?.status}`)

  const activeDuplicate = await webhook(project.id, delivery('main-active-duplicate'), payload())
  assert.equal(activeDuplicate.status, 202)
  assert.equal((await api(`/projects/${project.id}/releases`)).items.length, 1, 'active duplicate webhook created another release')

  const deployment = (await api('/deployments')).items.find((item) => item.release_id === release.id)
  assert.ok(deployment?.active, 'webhook deployment is not active')
  const deploymentDetail = await api(`/deployments/${deployment.id}`)
  assert.ok(deploymentDetail.health_checks.some((check) => check.status === 'healthy'), 'webhook deployment has no healthy readiness result')
  const evidence = JSON.stringify({ detail, logs: await api(`/deployments/${deployment.id}/logs?tail=100`), audit: await api('/audit') })
  assert.equal(evidence.includes(webhookSecret), false, 'webhook secret leaked through operator evidence')

  const cleanup = await api(`/projects/${project.id}`, { method: 'DELETE', csrf })
  const cleanupJob = await waitForJob(cleanup.job_id)
  assert.equal(cleanupJob.status, 'succeeded')
  project = null

  console.log(JSON.stringify({
    commit_sha: commitSha,
    release_id: release.id,
    status: detail.release.status,
    destination: destination.name,
    rejected_bad_signature: true,
    rejected_repository_mismatch: true,
    rejected_invalid_sha: true,
    manual_branch_ignored: true,
    unmatched_branch_ignored: true,
    delivery_retry_deduplicated: true,
    concurrent_release_deduplicated: true,
    active_release_deduplicated: true,
    webhook_secret_absent_from_evidence: true,
    cleanup_job: cleanup.job_id,
  }, null, 2))
} finally {
  if (project && csrf) {
    try {
      const cleanup = await api(`/projects/${project.id}`, { method: 'DELETE', csrf })
      const job = await waitForJob(cleanup.job_id)
      if (job.status !== 'succeeded') console.error(`cleanup failed for project ${project.id}`)
    } catch (error) {
      console.error(`cleanup required for project ${project.id}: ${error.message}`)
    }
  }
  await browser.close()
}
