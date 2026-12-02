import { chromium } from '@playwright/test'

const required = [
  'DEPLJ_ACCEPTANCE_BASE_URL',
  'DEPLJ_ACCEPTANCE_SETUP_TOKEN',
  'DEPLJ_ACCEPTANCE_CONTEXT',
  'DEPLJ_ACCEPTANCE_ADDRESS',
  'DEPLJ_ACCEPTANCE_IMAGE',
  'DEPLJ_ACCEPTANCE_RUNTIME_SECRET',
]

for (const name of required) {
  if (!process.env[name]) throw new Error(`${name} is required`)
}

const baseURL = process.env.DEPLJ_ACCEPTANCE_BASE_URL.replace(/\/$/, '')
const setupToken = process.env.DEPLJ_ACCEPTANCE_SETUP_TOKEN
const contextName = process.env.DEPLJ_ACCEPTANCE_CONTEXT
const advertisedAddress = process.env.DEPLJ_ACCEPTANCE_ADDRESS
const image = process.env.DEPLJ_ACCEPTANCE_IMAGE
const runtimeSecret = process.env.DEPLJ_ACCEPTANCE_RUNTIME_SECRET
const username = process.env.DEPLJ_ACCEPTANCE_USERNAME || 'acceptance-owner'
const password = process.env.DEPLJ_ACCEPTANCE_PASSWORD || 'acceptance-only correct horse battery staple'
const digest = image.match(/@sha256:([a-f0-9]{64})$/i)?.[1]
if (!digest) throw new Error('DEPLJ_ACCEPTANCE_IMAGE must be pinned by a full sha256 digest')

const browser = await chromium.launch()
const page = await browser.newPage({ baseURL })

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

async function publicRequest(path, body) {
  return page.evaluate(async ({ path, body }) => {
    const response = await fetch(`/api${path}`, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify(body),
    })
    return { status: response.status, payload: await response.json().catch(() => ({})) }
  }, { path, body })
}

try {
  await page.goto('/setup')
  const bootstrapBefore = await page.evaluate(() => fetch('/api/bootstrap').then((response) => response.json()))
  if (bootstrapBefore.configured) throw new Error('fresh acceptance control plane is already configured')
  if (JSON.stringify(bootstrapBefore).includes(setupToken)) throw new Error('setup token leaked through bootstrap before claim')
  const setupBody = {
    username,
    password,
    public_url: baseURL,
    host_address: advertisedAddress,
  }
  const missingClaim = await publicRequest('/setup', setupBody)
  if (missingClaim.status !== 422) throw new Error(`missing setup token returned ${missingClaim.status}, expected 422`)
  const invalidClaim = await publicRequest('/setup', { ...setupBody, setup_token: 'x'.repeat(48) })
  if (invalidClaim.status !== 403) throw new Error(`invalid setup token returned ${invalidClaim.status}, expected 403`)

  await page.getByLabel('First-run setup token').fill(setupToken)
  await page.getByLabel('Owner username').fill(username)
  await page.getByLabel('Owner password').fill(password)
  await page.getByLabel('Confirm password').fill(password)
  await page.getByRole('button', { name: 'Continue', exact: true }).click()
  await page.getByLabel('Deployment host address').fill(advertisedAddress)
  await page.getByRole('button', { name: 'Create owner and continue' }).click()
  await page.getByRole('heading', { name: 'Overview', exact: true }).waitFor()

  const session = await api('/auth/me')
  const csrf = session.csrf_token
  const bootstrapAfter = await page.evaluate(() => fetch('/api/bootstrap').then((response) => response.json()))
  if (!bootstrapAfter.configured || bootstrapAfter.public_url !== baseURL || bootstrapAfter.defaults?.host_address !== advertisedAddress) {
    throw new Error(`persisted setup boundary is incorrect: ${JSON.stringify(bootstrapAfter)}`)
  }
  if (JSON.stringify(bootstrapAfter).includes(setupToken)) throw new Error('setup token leaked through bootstrap after claim')
  const repeatedClaim = await publicRequest('/setup', { ...setupBody, setup_token: setupToken })
  if (repeatedClaim.status !== 409) throw new Error(`repeated setup returned ${repeatedClaim.status}, expected 409`)
  const auditBeforeDeployment = await api('/audit')
  if (JSON.stringify(auditBeforeDeployment).includes(setupToken)) throw new Error('setup token leaked through audit events')
  const browserStorage = await page.evaluate(() => ({
    local: { ...localStorage },
    session: { ...sessionStorage },
    cookie: document.cookie,
  }))
  if (JSON.stringify(browserStorage).includes(setupToken)) throw new Error('setup token leaked into browser storage')

  const destination = await api('/docker-destinations', {
    method: 'POST',
    csrf,
    body: {
      name: 'Acceptance loopback',
      context_name: contextName,
      advertised_address: advertisedAddress,
      bind_address: '0.0.0.0',
    },
  })

  const project = await api('/projects', {
    method: 'POST',
    csrf,
    body: {
      name: 'Remote destination fixture',
      slug: 'remote-destination-fixture',
      repository: {
        provider: 'oci',
        owner: 'registry',
        name: image.split('@sha256:')[0],
        clone_url: `oci://${image}`,
        default_branch: 'digest',
        private: false,
      },
      source_strategy: { kind: 'image', image, runtime_port: 8080 },
    },
  })

  const environment = await api(`/projects/${project.id}/environments`, {
    method: 'POST',
    csrf,
    body: {
      name: 'Production',
      slug: 'production',
      branch_pattern: 'image',
      trigger_mode: 'manual',
      auto_deploy: true,
      approval_required: false,
      preview_policy: 'candidate',
      health_path: '/health',
      readiness_timeout_seconds: 120,
      retention_count: 3,
      resource_limits: { memory: '256m', cpus: 0.5, pids_limit: 128 },
      docker_destination_id: destination.id,
    },
  })

  const secret = await api('/secrets', {
    method: 'POST',
    csrf,
    body: {
      scope_type: 'project',
      scope_id: project.id,
      name: 'acceptance_runtime_secret',
      value: runtimeSecret,
    },
  })
  await api(`/environments/${environment.id}/secrets`, {
    method: 'POST',
    csrf,
    body: {
      secret_id: secret.id,
      runtime_name: 'DEPLJ_ACCEPTANCE_SECRET',
      use_at_build: false,
    },
  })

  const release = await api(`/projects/${project.id}/releases`, {
    method: 'POST',
    csrf,
    body: {
      environment_id: environment.id,
      commit_sha: digest,
      ref_name: 'oci',
      actor: 'acceptance',
      trigger_kind: 'manual',
    },
  })

  const deadline = Date.now() + 180_000
  let current
  while (Date.now() < deadline) {
    current = await api(`/releases/${release.id}`)
    if (['active', 'failed', 'cancelled'].includes(current.release?.status)) break
    await page.waitForTimeout(2_000)
  }
  if (current?.release?.status !== 'active') {
    const lastEvent = [...(current?.job_events || []), ...(current?.events || [])].at(-1)
    throw new Error(`release ${release.id} ended in ${current?.release?.status || 'timeout'}: ${lastEvent?.message || 'no failure reason'}`)
  }

  const deployments = await api('/deployments')
  const deployment = deployments.items.find((item) => item.release_id === release.id)
  if (!deployment) throw new Error('active release is missing from deployment inventory')
  if (deployment.docker_destination_id !== destination.id) {
    throw new Error(`deployment destination id mismatch: ${deployment.docker_destination_id || 'missing'}`)
  }
  if (deployment.docker_destination_name !== 'Acceptance loopback') {
    throw new Error(`deployment destination name mismatch: ${deployment.docker_destination_name || 'missing'}`)
  }
  const logs = await api(`/deployments/${deployment.id}/logs?tail=100`)
  const serializedLogs = JSON.stringify(logs)
  if (serializedLogs.includes(runtimeSecret)) throw new Error('runtime secret leaked through deployment logs')
  if (!serializedLogs.includes('[REDACTED]')) throw new Error('runtime secret was not visibly redacted from deployment logs')
  const detail = await api(`/deployments/${deployment.id}`)

  console.log(JSON.stringify({
    release_id: release.id,
    status: current.release.status,
    destination: deployment.docker_destination_name,
    destination_id: deployment.docker_destination_id,
    runtime_name: deployment.runtime_name,
    services: detail.services,
    log_sources: logs.items.map((item) => ({ source: item.source, available: item.available })),
  }, null, 2))
} finally {
  await browser.close()
}
