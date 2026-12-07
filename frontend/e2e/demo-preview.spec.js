import { expect, test } from './fixtures'

test('the preview walkthrough reveals HTTPS after readiness and removes it on close', async ({ page }) => {
  await page.route('**/api/bootstrap', (route) => route.fulfill({ json: { configured: true, demo_mode: true, public_demo: true, version: '4.2.0' } }))
  await page.route('**/api/demo/session', (route) => route.fulfill({ json: { user: { id: 'guest', role: 'visitor', username: 'guest' }, csrf_token: 'fixture' } }))
  await page.route('**/api/dashboard', (route) => route.fulfill({ json: { demo_mode: true, counts: {}, recent_releases: [] } }))
  await page.route('**/api/diagnostics', (route) => route.fulfill({ json: {} }))
  await page.route('**/api/events', (route) => route.fulfill({ contentType: 'text/event-stream', body: '' }))
  const writes = []
  page.on('request', (request) => {
    const path = new URL(request.url()).pathname
    if (path.startsWith('/api/') && request.method() !== 'GET' && path !== '/api/demo/session') writes.push(path)
  })
  await page.goto('/dashboard')
  await page.getByRole('link', { name: 'Try the preview walkthrough' }).click()
  await expect(page.getByRole('heading', { name: 'Kubernetes PR preview' })).toBeVisible()
  await expect(page.getByText('Simulated HTTPS URL')).toHaveCount(0)
  await page.getByRole('button', { name: 'Apply reviewed commit' }).click()
  await expect(page.getByText('Simulated HTTPS URL')).toHaveCount(0)
  await page.getByRole('button', { name: 'Simulate readiness' }).click()
  await expect(page.getByText('Simulated HTTPS URL')).toBeVisible()
  await page.getByText('Open simulated preview').click()
  await expect(page.getByText('Launchpad welcome page served successfully.')).toBeVisible()
  await page.getByRole('button', { name: 'Close pull request' }).click()
  await expect(page.getByText('Simulated HTTPS URL')).toHaveCount(0)
  await expect(page.getByRole('heading', { name: 'Preview cleaned up' })).toBeVisible()
  await page.getByRole('button', { name: 'Run walkthrough again' }).click()
  await expect(page.getByRole('button', { name: 'Apply reviewed commit' })).toBeVisible()
  expect(writes).toEqual([])
})
