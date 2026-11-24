import assert from 'node:assert/strict'
import { mkdirSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { chromium } from '@playwright/test'

const baseURL = (process.env.DEPLJ_ACCEPTANCE_BASE_URL || 'http://127.0.0.1:8084').replace(/\/$/, '')
const username = process.env.DEPLJ_ACCEPTANCE_USERNAME || 'acceptance-owner'
const password = process.env.DEPLJ_ACCEPTANCE_PASSWORD || 'acceptance-only correct horse battery staple'
const evidenceDir = fileURLToPath(new URL('../test-results/live-security-boundary', import.meta.url))
mkdirSync(evidenceDir, { recursive: true })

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

let csrf
let original
try {
  await page.goto('/login')
  await page.getByLabel('Username').fill(username)
  await page.getByLabel('Password').fill(password)
  await page.getByRole('button', { name: 'Sign in' }).click()
  await page.getByRole('heading', { name: 'Know what is running before you change it.' }).waitFor()
  csrf = (await api('/auth/me')).csrf_token

  const initial = await api('/diagnostics')
  original = initial.security_boundary.attestations
  assert.equal(initial.security_boundary.automatic[0].ready, false)
  assert.match(initial.security_boundary.summary, /HTTPS required/)

  await page.goto('/settings')
  await page.getByRole('heading', { name: 'Production trust boundary' }).waitFor()
  for (const label of [
    'TLS proxy access is restricted',
    'Managed ports are firewalled',
    'Docker authority is restricted',
    'Docker credentials are protected',
  ]) await page.getByRole('checkbox', { name: new RegExp(label) }).check()
  await Promise.all([
    page.waitForResponse((response) => response.url().endsWith('/api/security-boundary') && response.request().method() === 'PUT'),
    page.getByRole('button', { name: 'Save boundary declaration' }).click(),
  ])

  const confirmed = await api('/diagnostics')
  assert.equal(confirmed.security_boundary.ready, false)
  assert.match(confirmed.security_boundary.summary, /HTTPS required origin; 4 of 4/)
  assert.equal(confirmed.gates.find((gate) => gate.id === 'trust-boundary').ready, false)
  assert.equal(confirmed.release_ready, false)
  assert.equal(confirmed.security_boundary.confirmed_by, username)

  await page.reload()
  await page.getByRole('heading', { name: 'Production trust boundary' }).waitFor()
  await page.screenshot({ path: `${evidenceDir}/trust-boundary.png`, fullPage: true })
  await page.setViewportSize({ width: 320, height: 800 })
  await page.reload()
  await page.getByRole('heading', { name: 'Production trust boundary' }).waitFor()
  assert.ok(await page.locator('html').evaluate((element) => element.scrollWidth - element.clientWidth <= 1), 'settings page overflowed at 320px')
  await page.screenshot({ path: `${evidenceDir}/trust-boundary-mobile.png`, fullPage: true })

  console.log(JSON.stringify({
    automatic_tls_probe: false,
    confirmations_persisted: true,
    release_gate_fail_closed: true,
    audit_actor: confirmed.security_boundary.confirmed_by,
    responsive_320px: true,
  }, null, 2))
} finally {
  if (csrf && original) {
    try { await api('/security-boundary', { method: 'PUT', body: original, csrf }) } catch (error) { console.error(`boundary restore required: ${error.message}`) }
  }
  await browser.close()
}
