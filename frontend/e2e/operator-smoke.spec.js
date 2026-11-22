import { expect, test } from '@playwright/test'

const bootstrap = {
  configured: true,
  product: 'DEPLj',
  version: '0.0.1',
  public_url: 'https://deploy.example.test',
  defaults: { host_address: '192.0.2.10', port_start: 22000, port_end: 22999 },
}

async function mockDashboard(page, configured = true) {
  await page.route('**/api/bootstrap', (route) => route.fulfill({ json: { ...bootstrap, configured } }))
  await page.route('**/api/auth/me', (route) => route.fulfill({ json: { user: { id: 'owner-1', username: 'owner', role: 'owner' }, csrf_token: 'test-csrf' } }))
  await page.route('**/api/dashboard', (route) => route.fulfill({ json: { counts: { projects: 1, active_deployments: 1, failed_jobs: 0, running_jobs: 0 }, recent_releases: [] } }))
  await page.route('**/api/diagnostics', (route) => route.fulfill({ json: { ready: true, database: { available: true }, worker: { available: true }, dependencies: [], public_url: bootstrap.public_url, host_address: bootstrap.defaults.host_address, port_range: { start: 22000, end: 22999 } } }))
  await page.route('**/api/events', (route) => route.fulfill({ status: 200, contentType: 'text/event-stream', body: '' }))
}

test('an authenticated owner can open the operations dashboard', async ({ page }) => {
  await mockDashboard(page)
  await page.goto('/dashboard')
  await expect(page.getByRole('heading', { name: 'Deployment state at a glance.' })).toBeVisible()
  const navigation = page.getByRole('complementary', { name: 'Primary navigation' })
  await expect(navigation).toContainText('Projects')
  await expect(navigation.getByText('0.0.1')).toBeVisible()
})

test('first-run setup accepts a valid origin and deployment address', async ({ page }) => {
  await mockDashboard(page, false)
  await page.route('**/api/setup', async (route) => {
    const body = route.request().postDataJSON()
    expect(body.setup_token).toBe('a-test-only-first-run-token-value')
    expect(body.public_url).toBe('https://deploy.example.test')
    expect(body.host_address).toBe('192.0.2.10')
    await route.fulfill({ json: { user: { id: 'owner-1', username: body.username, role: 'owner' }, csrf_token: 'test-csrf' } })
  })
  await page.goto('/setup')
  await page.getByLabel('First-run setup token').fill('a-test-only-first-run-token-value')
  await page.getByLabel('Owner username').fill('owner')
  await page.getByLabel('Owner password').fill('correct horse battery staple')
  await page.getByRole('button', { name: 'Create owner and continue' }).click()
  await expect(page.getByRole('heading', { name: 'Deployment state at a glance.' })).toBeVisible()
})
