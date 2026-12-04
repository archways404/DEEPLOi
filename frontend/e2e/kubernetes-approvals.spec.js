import { expect, test } from '@playwright/test'

test('Kubernetes plan submission, review and apply are separate actions', async ({ page }) => {
  const hash = 'a'.repeat(64)
  const image = `nginx@sha256:${hash}`
  const group = { id: 'alpha', name: 'Alpha' }
  const environment = {
    id: 'prod', name: 'Production', project_name: 'Alpha source', project_slug: 'app',
    branch_pattern: 'main', runtime_engine: 'kubernetes', required_reviewers: 1,
    cluster_id: 'edge', cluster_name: 'Edge', kubernetes_namespace: 'production',
  }
  let owner = true
  let pending = false
  let approved = false
  await page.route('**/api/**', async (route) => {
    const path = new URL(route.request().url()).pathname.slice('/api'.length)
    const respond = (json) => route.fulfill({ json })
    if (path === '/bootstrap') return respond({ configured: true, demo_mode: false })
    if (path === '/auth/me') return respond({ user: { id: owner ? 'owner' : 'admin', username: owner ? 'owner' : 'admin', role: owner ? 'owner' : 'member' }, csrf_token: 'csrf' })
    if (path === '/events') return route.fulfill({ contentType: 'text/event-stream', body: ': connected\n\n' })
    if (path === '/projects' || path === '/clusters/edge/applications') return respond({ items: [] })
    if (path === '/environments') return respond({ items: [environment] })
    if (path === '/clusters') return respond({ items: [{ id: 'edge', name: 'Edge', status: 'connected', ownership_class: 'external' }] })
    if (path === '/applications/plan') return respond({
      application: 'app', namespace: 'production', production_ready: true,
      manifest_hash: hash, components: [], migrations: [], warnings: [], manifest_yaml: 'kind: Deployment',
    })
    if (path === '/clusters/edge/applications/apply') {
      expect(route.request().postDataJSON()).toMatchObject({ environment_id: 'prod', plan_hash: hash })
      pending = true
      return respond({ status: 'awaiting_approval', approval_id: 'plan', group_id: 'alpha' })
    }
    if (path === '/project-groups/alpha') return respond({
      project: group, environments: [environment], sources: [], recent_releases: [], role: owner ? null : 'admin',
    })
    if (path === '/project-groups/alpha/kubernetes-approvals') return respond({ items: pending ? [{
      id: 'plan', environment_id: 'prod', application: 'app', cluster_name: 'Edge', environment_name: 'Production', namespace: 'production',
      manifest_hash: hash, required_reviewers: 1, approval_count: Number(approved), approved,
      checkgate: { integration_id: 'production-flags', name: 'Production flags', status: 'connected', dashboard_url: 'https://flags.example.test/flags' },
      can_approve: !owner && !approved, can_apply: approved,
      summary: { images: [{ name: 'web', image }], migrations: [], components: [] },
    }] : [] })
    if (path === '/kubernetes-deployment-requests/plan/comparison') return respond({
      baseline_revision: 'previous', candidate_revision: hash, manifest_changed: true,
      component_changes: [{ name: 'web', kind: 'changed', before: { workload: 'Deployment', replicas: 1 }, after: { workload: 'Deployment', replicas: 3 } }],
    })
    if (path === '/environments/prod/checkgate/flags') {
      expect(new URL(route.request().url()).searchParams.get('connection_id')).toBe('production-flags')
      return respond({ checked_at: '2026-01-01T10:00:00Z', items: [{ key: 'new-search', is_enabled: true }] })
    }
    if (path.endsWith('/plan/approve')) {
      approved = true
      return route.fulfill({ status: 204 })
    }
    if (path.endsWith('/plan/apply')) {
      pending = false
      return respond({ status: 'queued', job_id: 'apply-job' })
    }
    return route.fulfill({ status: 404, json: {} })
  })
  await page.goto('/clusters?plan=true&environment=prod')
  await page.getByRole('button', { name: 'Validate and render' }).click()
  await page.getByRole('button', { name: 'Request deployment approval' }).click()
  await expect(page.getByText('Deployment approval requested')).toBeVisible()
  await page.getByRole('link', { name: 'Open project approvals' }).click()
  await expect(page.getByText('0 of 1 approvals')).toBeVisible()
  await expect(page.getByRole('button', { name: 'Apply approved plan' })).toHaveCount(0)

  owner = false
  await page.reload()
  await page.getByText('Plan details', { exact: true }).click()
  await expect(page.getByText(image, { exact: true })).toBeVisible()
  await expect(page.getByRole('link', { name: /CheckGate flags for Production flags/ })).toHaveAttribute('href', 'https://flags.example.test/flags')
  await page.getByText('Compare with last healthy revision', { exact: true }).click()
  await expect(page.getByText('Deployment, 3 replicas', { exact: true })).toBeVisible()
  await page.getByText('CheckGate flag status', { exact: true }).click()
  await expect(page.getByText('new-search')).toBeVisible()
  await expect(page.getByText('Enabled', { exact: true })).toBeVisible()
  await page.getByRole('button', { name: 'Approve plan', exact: true }).click()
  await page.getByRole('dialog').getByRole('button', { name: 'Approve plan', exact: true }).click()
  await expect(page.getByText('1 of 1 approvals')).toBeVisible()
  await page.getByRole('button', { name: 'Apply approved plan' }).click()
  await page.getByRole('dialog').getByRole('button', { name: 'Apply approved plan' }).click()
  await expect(page.getByText('Kubernetes deployment queued.')).toBeVisible()
})
