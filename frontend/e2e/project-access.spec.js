import { expect, test } from '@playwright/test'

test('a teammate accepts an invitation and can only navigate assigned projects', async ({ page }) => {
  const calls = []
  const group = { id: 'alpha', name: 'Alpha', source_count: 1, environment_count: 1 }
  const user = { id: 'member', username: 'teammate', role: 'member' }
  let signedIn = false
  let role = 'operator'

  await page.route('**/api/**', async (route) => {
    const path = new URL(route.request().url()).pathname.slice('/api'.length)
    calls.push(path)
    if (path === '/bootstrap') return route.fulfill({ json: { configured: true, demo_mode: false } })
    if (path === '/auth/me') return signedIn ? route.fulfill({ json: { user, csrf_token: 'csrf' } }) : route.fulfill({ status: 401, json: {} })
    if (path === '/auth/accept-invitation') {
      expect(route.request().postDataJSON()).toEqual({ token: 'test-invite', password: 'a-test-password' })
      return route.fulfill({ json: { username: 'teammate' } })
    }
    if (path === '/auth/login') {
      signedIn = true
      return route.fulfill({ json: { user, csrf_token: 'csrf' } })
    }
    if (path === '/project-groups') return route.fulfill({ json: { items: [group] } })
    if (path === '/project-groups/alpha') return route.fulfill({ json: {
      project: group, role, sources: [], environments: [],
      recent_releases: [{
        id: 'ready', project_name: 'Alpha source', environment_name: 'Staging',
        commit_sha: 'abcdef1', created_at: '2026-01-01T10:00:00Z', status: 'ready', can_promote: true,
      }],
    } })
    if (path === '/project-groups/alpha/releases/ready/promote') {
      expect(route.request().headers()['x-csrf-token']).toBe('csrf')
      return route.fulfill({ status: 202, json: { job_id: 'queued' } })
    }
    return route.fulfill({ status: 403, json: {} })
  })

  await page.goto('/invite#token=test-invite')
  await page.getByLabel('Choose a password').fill('a-test-password')
  await page.getByLabel('Confirm password').fill('a-test-password')
  await page.getByRole('button', { name: 'Create account' }).click()
  await expect(page.getByLabel('Username')).toHaveValue('teammate')
  await page.getByLabel('Password', { exact: true }).fill('a-test-password')
  await page.getByRole('button', { name: 'Sign in', exact: true }).click()
  await page.getByRole('link', { name: /Alpha/ }).click()
  await expect(page.getByRole('heading', { name: 'Alpha' })).toBeVisible()
  await expect(page.getByRole('button', { name: 'Project access' })).toHaveCount(0)
  await page.getByRole('button', { name: 'Promote release' }).click()
  await page.getByRole('dialog').getByRole('button', { name: 'Promote release' }).click()
  await expect(page.getByRole('button', { name: 'Promotion queued' })).toBeDisabled()

  role = 'viewer'
  await page.reload()
  await expect(page.getByText(/^viewer$/i)).toBeVisible()
  await expect(page.getByRole('button', { name: 'Promote release' })).toHaveCount(0)
  await page.goto('/settings')
  await expect(page).toHaveURL(/\/projects$/)
  expect(calls).not.toContain('/events')
  expect(calls).not.toContain('/dashboard')
  expect(calls).not.toContain('/projects')
})

test('the owner can issue and revoke a one-time invitation from the project page', async ({ page }) => {
  const group = { id: 'alpha', name: 'Alpha' }
  const invitation = { id: 'invite-1', username: 'teammate', role: 'viewer', expires_at: '2026-01-02T10:00:00Z' }
  let pending = []

  await page.route('**/api/**', async (route) => {
    const path = new URL(route.request().url()).pathname.slice('/api'.length)
    const method = route.request().method()
    if (path === '/bootstrap') return route.fulfill({ json: { configured: true, demo_mode: false } })
    if (path === '/auth/me') return route.fulfill({ json: { user: { id: 'owner', username: 'owner', role: 'owner' }, csrf_token: 'csrf' } })
    if (path === '/projects') return route.fulfill({ json: { items: [] } })
    if (path === '/events') return route.fulfill({ contentType: 'text/event-stream', body: ': connected\n\n' })
    if (path === '/project-groups/alpha') return route.fulfill({ json: { project: group, sources: [], environments: [], recent_releases: [] } })
    if (path === '/project-groups/alpha/access' && method === 'POST') {
      expect(route.request().postDataJSON()).toEqual({ username: 'teammate', role: 'viewer' })
      pending = [invitation]
      return route.fulfill({ status: 201, json: { ...invitation, token: 'one-time-token' } })
    }
    if (path === '/project-groups/alpha/access') return route.fulfill({ json: { members: [], invitations: pending } })
    if (path === '/project-groups/alpha/access/invitations/invite-1' && method === 'DELETE') {
      pending = []
      return route.fulfill({ status: 204 })
    }
    return route.fulfill({ status: 404, json: {} })
  })

  await page.goto('/projects/groups/alpha')
  await page.getByRole('button', { name: 'Project access' }).click()
  await page.getByLabel('Teammate username').fill('teammate')
  await page.getByRole('button', { name: 'Grant access' }).click()
  await expect(page.getByLabel('Invitation link')).toHaveValue(/\/invite#token=one-time-token$/)
  await page.getByRole('button', { name: 'Revoke invitation for teammate' }).click()
  await page.getByRole('dialog').getByRole('button', { name: 'Revoke invitation' }).click()
  await expect(page.getByLabel('Invitation link')).toHaveCount(0)
  await expect(page.getByRole('heading', { name: 'Pending invitations' })).toHaveCount(0)
})
