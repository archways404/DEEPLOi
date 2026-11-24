import { chromium } from '@playwright/test'

const required = [
  'DEPLJ_ACCEPTANCE_BASE_URL',
  'DEPLJ_ACCEPTANCE_CONTEXT',
  'DEPLJ_ACCEPTANCE_USERNAME',
  'DEPLJ_ACCEPTANCE_PASSWORD',
]
for (const name of required) {
  if (!process.env[name]) throw new Error(`${name} is required`)
}

const baseURL = process.env.DEPLJ_ACCEPTANCE_BASE_URL.replace(/\/$/, '')
const browser = await chromium.launch()
const page = await browser.newPage({ baseURL })

async function api(path, options = {}) {
  return page.evaluate(async ({ path, options }) => {
    const response = await fetch(`/api${path}`, { credentials: 'same-origin', ...options })
    const payload = await response.json().catch(() => ({}))
    if (!response.ok) throw new Error(`${path}: ${payload.error?.message || response.status}`)
    return payload
  }, { path, options })
}

try {
  await page.goto('/login')
  await page.getByLabel('Username').fill(process.env.DEPLJ_ACCEPTANCE_USERNAME)
  await page.getByLabel('Password').fill(process.env.DEPLJ_ACCEPTANCE_PASSWORD)
  await page.getByRole('button', { name: 'Sign in' }).click()
  await page.getByRole('heading', { name: 'Know what is running before you change it.' }).waitFor()

  const [destinations, deployments, capacity, ready, live, diagnostics] = await Promise.all([
    api('/docker-destinations'),
    api('/deployments'),
    api('/docker-capacity'),
    fetch(`${baseURL}/health/ready`).then(async (response) => ({ ok: response.ok, body: await response.json() })),
    fetch(`${baseURL}/health/live`).then(async (response) => ({ ok: response.ok, body: await response.json() })),
    api('/diagnostics'),
  ])
  const destination = destinations.items.find((item) => item.context_name === process.env.DEPLJ_ACCEPTANCE_CONTEXT)
  if (!destination) throw new Error('persisted Docker destination is missing after restart')
  const deployment = deployments.items.find((item) => item.docker_destination_id === destination.id && item.active)
  if (!deployment) throw new Error('active remote deployment is missing after restart')
  const engine = capacity.items.find((item) => item.id === destination.id)
  if (!engine?.metrics?.available) throw new Error(`remote capacity unavailable after restart: ${engine?.metrics?.detail || 'missing engine'}`)
  const logs = await api(`/deployments/${deployment.id}/logs?tail=100`)
  if (!logs.items.some((item) => item.available)) throw new Error('remote deployment logs are unavailable after restart')
  if (!ready.ok || ready.body.status !== 'ready') throw new Error('control plane is not ready after restart')
  if (!live.ok || live.body.status !== 'alive') throw new Error('control plane is not live after restart')
  if (!diagnostics.database?.available || !diagnostics.worker?.available) throw new Error('settings diagnostics did not recover database and worker availability')

  console.log(JSON.stringify({
    ready: ready.body,
    live: live.body,
    diagnostics: { database: diagnostics.database, worker: diagnostics.worker },
    destination: { id: destination.id, name: destination.name, context: destination.context_name },
    deployment: { id: deployment.id, runtime_name: deployment.runtime_name, status: deployment.status },
    capacity: engine.metrics.summary,
    log_sources: logs.items.map((item) => ({ source: item.source, available: item.available })),
  }, null, 2))
} finally {
  await browser.close()
}
