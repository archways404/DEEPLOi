import assert from 'node:assert/strict'
import { mkdirSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { chromium } from '@playwright/test'

const baseURL = (process.env.DEPLJ_ACCEPTANCE_BASE_URL || 'http://127.0.0.1:8084').replace(/\/$/, '')
const username = process.env.DEPLJ_ACCEPTANCE_USERNAME || 'acceptance-owner'
const password = process.env.DEPLJ_ACCEPTANCE_PASSWORD || 'acceptance-only correct horse battery staple'
const slug = 'voidauth-contract-acceptance'
const routeDomain = 'voidauth-contract.test'
const groups = ['platform', 'security']
const evidenceDir = fileURLToPath(new URL('../test-results/live-voidauth-fallback', import.meta.url))
mkdirSync(evidenceDir, { recursive: true })

const browser = await chromium.launch()
const page = await browser.newPage({ baseURL })
page.setDefaultTimeout(15_000)

async function api(path, { method = 'GET', body, csrf } = {}) {
  const result = await rawApi(path, { method, body, csrf })
  if (!result.ok) throw new Error(`${method} ${path}: ${result.payload.error?.message || result.status}`)
  return result.payload
}

async function rawApi(path, { method = 'GET', body, csrf } = {}) {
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
    return {
      ok: response.ok,
      status: response.status,
      payload: await response.json().catch(() => ({})),
    }
  }, { path, method, body, csrf })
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

  const stale = (await api('/projects')).items.filter((item) => item.slug === slug)
  for (const item of stale) {
    const staleRoutes = (await api('/routes')).items.filter((route) => route.project_name === item.name)
    for (const route of staleRoutes) await api(`/routes/${route.id}`, { method: 'DELETE', csrf })
    const cleanup = await api(`/projects/${item.id}`, { method: 'DELETE', csrf })
    assert.equal((await waitForJob(cleanup.job_id)).status, 'succeeded')
  }

  project = await api('/projects', {
    method: 'POST',
    csrf,
    body: {
      name: 'VoidAuth fallback acceptance',
      slug,
      description: 'Disposable guided-manual protection contract',
      repository: { provider: 'github', owner: 'nickovivar', name: 'simple-health-endpoint', clone_url: 'https://github.com/nickovivar/simple-health-endpoint.git', default_branch: 'main', private: false },
      source_strategy: { kind: 'dockerfile', context: '.', dockerfile: 'Dockerfile', target: null, build_args: [], runtime_port: 3000 },
    },
  })
  const environment = await api(`/projects/${project.id}/environments`, {
    method: 'POST',
    csrf,
    body: { name: 'Acceptance', slug: 'acceptance', branch_pattern: 'main', trigger_mode: 'manual', auto_deploy: false, approval_required: true, preview_policy: 'candidate', health_path: '/health', readiness_timeout_seconds: 180, retention_count: 2, resource_limits: { memory: '512m', cpus: 1, pids_limit: 128 } },
  })

  const created = await api('/routes', {
    method: 'POST',
    csrf,
    body: { environment_id: environment.id, service_name: 'app', domain: routeDomain, path: '/console', tls_mode: 'none', dns_mode: 'none', protection_mode: 'voidauth', allowed_groups: [' platform ', 'security', 'platform'] },
  })
  routeId = created.id
  assert.equal(created.status, 'manual_action_required')
  assert.equal(created.manual_action.blocking, true)
  assert.deepEqual(created.manual_action.groups, groups)

  const listed = (await api('/routes')).items.find((route) => route.id === routeId)
  assert.equal(listed.status, 'manual_action_required')
  assert.equal(listed.external_resource_id, null)
  assert.deepEqual(listed.allowed_groups, groups)
  assert.equal(listed.manual_action.target, `${routeDomain}/console`)
  assert.equal(listed.desired_state.protection_mode, 'voidauth')

  for (const action of ['preview', 'reconcile']) {
    const blocked = await rawApi(`/routes/${routeId}/${action}`, { method: 'POST', csrf })
    assert.equal(blocked.status, 409)
    assert.match(blocked.payload.error.message, /guided manual mode/)
  }

  const diagnostics = await api('/diagnostics')
  const gate = diagnostics.gates.find((item) => item.id === 'voidauth')
  assert.equal(diagnostics.release_ready, false)
  assert.equal(gate.required, true)
  assert.equal(gate.ready, false)
  assert.match(gate.detail, /1 protected route/)

  await page.goto(`/routes?focus=${routeId}`)
  const manualStatus = page.getByRole('status', { name: 'VoidAuth action required' })
  await manualStatus.waitFor()
  assert.match(await manualStatus.textContent(), /Traffic remains blocked/)
  assert.match(await manualStatus.textContent(), /Groups: platform, security/)
  assert.equal(await page.getByRole('button', { name: 'Preview' }).isDisabled(), true)
  assert.equal(await page.getByRole('button', { name: 'Reconcile' }).isDisabled(), true)
  await page.reload()
  await page.getByRole('status', { name: 'VoidAuth action required' }).waitFor()
  await page.screenshot({ path: `${evidenceDir}/guided-manual-route.png`, fullPage: true })
  await page.setViewportSize({ width: 320, height: 800 })
  await page.reload()
  await page.getByRole('status', { name: 'VoidAuth action required' }).waitFor()
  assert.ok(await page.locator('html').evaluate((element) => element.scrollWidth - element.clientWidth <= 1), 'route page overflowed at 320px')
  await page.screenshot({ path: `${evidenceDir}/guided-manual-route-mobile.png`, fullPage: true })

  await page.getByRole('button', { name: 'Remove' }).click()
  const dialog = page.getByRole('dialog', { name: 'Remove managed route' })
  await dialog.getByRole('button', { name: 'Remove managed route' }).click()
  await page.getByRole('heading', { name: 'No routes configured' }).waitFor()
  routeId = null

  const cleanup = await api(`/projects/${project.id}`, { method: 'DELETE', csrf })
  assert.equal((await waitForJob(cleanup.job_id)).status, 'succeeded')
  project = null
  console.log(JSON.stringify({ target_version: '1.19.2', mode: 'guided_manual', state_persisted: true, preview_blocked: true, reconcile_blocked: true, release_gate_blocked: true, ui_action_visible: true, recovery_delete: true, cleanup_job: cleanup.job_id }, null, 2))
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
