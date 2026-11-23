import { expect, test } from '@playwright/test'

const bootstrap = {
  configured: true,
  product: 'DEPLj',
  version: '0.0.2',
  public_url: 'https://deploy.example.test',
  defaults: { host_address: '192.0.2.10', port_start: 22000, port_end: 22999 },
}

async function mockDashboard(page, configured = true) {
  await page.route('**/api/bootstrap', (route) => route.fulfill({ json: { ...bootstrap, configured } }))
  await page.route('**/api/auth/me', (route) => route.fulfill({ json: { user: { id: 'owner-1', username: 'owner', role: 'owner' }, csrf_token: 'test-csrf' } }))
  await page.route('**/api/dashboard', (route) => route.fulfill({ json: { counts: { projects: 1, active_deployments: 1, failed_jobs: 0, running_jobs: 0, connected_clusters: 0 }, recent_releases: [] } }))
  await page.route('**/api/diagnostics', (route) => route.fulfill({ json: { ready: true, database: { available: true }, worker: { available: true }, dependencies: [], public_url: bootstrap.public_url, host_address: bootstrap.defaults.host_address, port_range: { start: 22000, end: 22999 } } }))
  await page.route('**/api/events', (route) => route.fulfill({ status: 200, contentType: 'text/event-stream', body: '' }))
}

test('an authenticated owner can open the operations dashboard', async ({ page }) => {
  await mockDashboard(page)
  await page.goto('/dashboard')
  await expect(page.getByRole('heading', { name: 'Know what is running before you change it.' })).toBeVisible()
  const navigation = page.getByRole('complementary', { name: 'Primary navigation' })
  await expect(navigation).toContainText('Projects')
  await expect(navigation.getByText('v0.0.2')).toBeVisible()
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
  await expect(page.getByRole('heading', { name: 'Know what is running before you change it.' })).toBeVisible()
})

test('an operator can follow traffic, routing, and combined runtime output', async ({ page }) => {
  await mockDashboard(page)
  await page.route('**/api/observability', (route) => route.fulfill({ json: {
    host: { cpu_percent: 18.4, memory_used_bytes: 4_294_967_296, memory_total_bytes: 17_179_869_184, process: { cpu_percent: 1.8, disk_written_bytes: 4096, disk_read_bytes: 8192 } },
    database: { engine: 'SQLite', journal_mode: 'wal', query_latency_ms: 0.42, pool_size: 8, pool_idle: 7, database_bytes: 1_048_576, wal_bytes: 4096, page_count: 256, free_pages: 4 },
    containers: { available: true, items: [{ name: 'studio-api', memory: '96 MiB / 1 GiB', network_io: '2 MB / 1 MB', block_io: '4 MB / 2 MB' }] },
    traffic: { in_flight: 1, total_requests: 42, recent: [{ id: 'request-1', method: 'GET', path: '/api/projects', status: 200, duration_ms: 4.2, occurred_at: new Date().toISOString() }] },
  } }))
  await page.route('**/api/routes', (route) => route.fulfill({ json: { items: [{ id: 'route-1', domain: 'studio.example.test', path: '/', tls_mode: 'managed', protection_mode: 'voidauth', project_name: 'Studio', environment_name: 'production', status: 'active' }] } }))
  await page.route('**/api/deployments', (route) => route.fulfill({ json: { items: [{ id: 'deployment-1', project_name: 'Studio', environment_name: 'production', engine: 'docker', service_count: 2, active: true }] } }))
  await page.route('**/api/projects', (route) => route.fulfill({ json: { items: [{ id: 'project-1', name: 'Studio' }] } }))
  await page.route('**/api/console**', (route) => route.fulfill({ json: { items: [{ project_name: 'Studio', environment_name: 'production', source: 'studio-api', available: true, logs: 'INFO request completed status=200' }] } }))
  await page.route('**/api/traffic/events', (route) => route.fulfill({ status: 200, contentType: 'text/event-stream', body: '' }))

  await page.goto('/observability')
  await expect(page.getByRole('heading', { name: 'Follow the request through the system.' })).toBeVisible()
  await expect(page.getByText('/api/projects')).toBeVisible()
  await expect(page.getByText('studio.example.test')).toBeVisible()
  await expect(page.getByText('INFO request completed status=200')).toBeVisible()
})
