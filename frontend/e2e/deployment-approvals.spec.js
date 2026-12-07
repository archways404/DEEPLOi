import { expect, test } from './fixtures'

test('the owner can require approvals and a project admin can review before promotion', async ({ page }) => {
  let owner = true
  let required = 0
  let approvals = 0
  let expired = false
  let rejected = false
  let flagReads = 0
  let checkGateDown = true
  const checkgate = { integration_id: 'production-flags', name: 'Production flags', status: 'connected', dashboard_url: 'https://flags.example.test/flags' }
  const environment = { id: 'prod', name: 'Production', project_name: 'Alpha source', runtime_engine: 'docker', branch_pattern: 'main' }
  await page.route('**/api/**', async (route) => {
    const path = new URL(route.request().url()).pathname.slice('/api'.length)
    if (path === '/bootstrap') return route.fulfill({ json: { configured: true, demo_mode: false } })
    if (path === '/auth/me') return route.fulfill({ json: {
      user: { id: owner ? 'owner' : 'admin', username: owner ? 'owner' : 'admin', role: owner ? 'owner' : 'member' },
      csrf_token: 'csrf',
    } })
    if (path === '/events') return route.fulfill({ contentType: 'text/event-stream', body: ': connected\n\n' })
    if (path === '/projects') return route.fulfill({ json: { items: [] } })
    if (path === '/project-groups/alpha') return route.fulfill({ json: {
      project: { id: 'alpha', name: 'Alpha' }, role: owner ? null : 'admin', sources: [],
      environments: [{ ...environment, required_reviewers: required }],
      recent_releases: [{
        id: 'ready', project_id: 'a', project_name: 'Alpha source', environment_name: 'Production', environment_id: 'prod', checkgate,
        commit_sha: 'abc1234', created_at: '2026-01-01T10:00:00Z', status: 'ready',
        required_reviewers: required, approval_count: approvals, approved: approvals > 0, approval_expired: expired, approval_rejected: rejected,
        policy_revision: 1, can_approve: required > 0 && !expired && !rejected, can_reject: required > 0 && !expired && !rejected, can_promote: approvals >= required && !expired && !rejected,
      }],
    } })
    if (path === '/releases/ready/comparison') {
      return route.fulfill({ json: { baseline_revision: 'old-revision', candidate_revision: 'abc1234',
        running: { images: [{ service: 'app', digest: 'sha256:running' }], readiness: [] },
        candidate: { images: [{ service: 'app', digest: 'sha256:candidate' }], readiness: [{ target: 'http://192.0.2.10:22001', status: 'passed', status_code: 200 }] },
        routes: [{ domain: 'alpha.example.test', path: '/', running: '192.0.2.10:22000', candidate: '192.0.2.10:22001' }],
        variable_changes: [{ name: 'API_TOKEN', kind: 'changed' }] } })
    }
    if (path === '/environments/prod/checkgate/flags') {
      expect(new URL(route.request().url()).searchParams.get('connection_id')).toBe('production-flags')
      flagReads += 1
      if (checkGateDown) return route.fulfill({ status: 502, json: { error: { message: 'CheckGate could not be reached' } } })
      const approval = new URL(route.request().url()).searchParams.get('review_id') === 'ready'
      return route.fulfill({ json: { checked_at: '2026-01-01T10:00:00Z', items: [{ key: 'new-checkout', is_enabled: false }], observation: approval ? 'fixture-observation' : null } })
    }
    if (path.endsWith('/approval-rule')) {
      expect(route.request().postDataJSON()).toEqual({ required_reviewers: 1, approval_expiry_hours: 72, approval_escalation_hours: 24 })
      required = 1
      return route.fulfill({ status: 204 })
    }
    if (path.endsWith('/renew-approval')) {
      approvals = 0
      expired = false
      return route.fulfill({ status: 204 })
    }
    if (path.endsWith('/reject-approval')) {
      expect(route.request().postDataJSON()).toEqual({ policy_revision: 1, reason: 'Missing smoke test' })
      rejected = true
      return route.fulfill({ status: 204 })
    }
    if (path.endsWith('/approval-history')) {
      const before = new URL(route.request().url()).searchParams.get('before')
      const entry = { actor: 'admin', target_id: 'ready', subject: 'Alpha source', environment: 'Production', revision: 'abc1234', created_at: '2026-01-01T10:00:00Z' }
      return route.fulfill({ json: before ? {
        items: [{ ...entry, id: 1, action: 'deployment_approval.approve', flag_observation_id: 'observation-1' }], next_before: null,
      } : {
        items: [{ ...entry, id: 2, action: 'deployment_approval.reject', reason: 'Missing smoke test' }], next_before: 2,
      } })
    }
    if (path.endsWith('/flag-observations/observation-1')) return route.fulfill({ json: {
      observed_at: '2026-01-01T10:00:00Z', items: [{ key: 'new-checkout', is_enabled: false }],
      changes: [{ key: 'new-checkout', before: false, now: true }],
    } })
    if (path.endsWith('/approval')) {
      expect(route.request().postDataJSON()).toEqual({ policy_revision: 1, checkgate_observation: 'fixture-observation' })
      approvals = 1
      return route.fulfill({ json: { approval_count: 1 } })
    }
    return route.fulfill({ status: 404, json: {} })
  })

  await page.goto('/projects/groups/alpha')
  await page.getByRole('button', { name: 'Approval rule', exact: true }).click()
  const rule = page.getByRole('dialog')
  await rule.getByRole('button', { name: /Required reviewers/ }).click()
  await rule.getByRole('option', { name: '1 approval', exact: true }).click()
  await rule.getByLabel('Escalate after (hours)').fill('24')
  await rule.getByLabel('Expire after (hours)').fill('24')
  await expect(rule.getByRole('button', { name: 'Save rule' })).toBeDisabled()
  await rule.getByLabel('Expire after (hours)').fill('72')
  await rule.getByRole('button', { name: 'Save rule' }).click()
  await expect(page.getByText('0 of 1 approvals')).toBeVisible()

  owner = false
  await page.reload()
  await expect(page.getByRole('button', { name: 'Project access' })).toBeVisible()
  await expect(page.getByRole('button', { name: 'Approval rule', exact: true })).toHaveCount(0)
  await expect(page.getByRole('button', { name: 'Promote release' })).toHaveCount(0)
  await page.getByRole('button', { name: 'Approve release' }).click()
  const review = page.getByRole('dialog', { name: 'Approve deployment?' })
  await review.getByText('Compare with active release', { exact: true }).click()
  await expect(review.getByText('old-revision')).toBeVisible()
  await expect(review.getByRole('region', { name: 'Running' })).toContainText('sha256:running')
  await expect(review.getByRole('region', { name: 'Candidate' })).toContainText('HTTP 200')
  await expect(review.getByText('alpha.example.test/')).toBeVisible()
  await expect(review.getByText('API_TOKEN', { exact: true })).toBeVisible()
  expect(flagReads).toBe(0)
  await review.getByText('CheckGate flag status', { exact: true }).press('Enter')
  await expect(review.getByText('CheckGate could not be reached')).toBeVisible()
  await expect(review.getByRole('button', { name: 'Approve release' })).toBeEnabled()
  checkGateDown = false
  await review.getByRole('button', { name: 'Try again' }).click()
  await expect(review.getByText('new-checkout')).toBeVisible()
  await expect(review.getByText('Disabled', { exact: true })).toBeVisible()
  await review.getByRole('button', { name: 'Approve release' }).click()
  await expect(page.getByText('1 of 1 approvals')).toBeVisible()
  await expect(page.getByRole('button', { name: 'Promote release' })).toBeEnabled()

  owner = true
  expired = true
  await page.reload()
  await expect(page.getByText('Approval expired', { exact: true })).toBeVisible()
  await expect(page.getByRole('button', { name: 'Promote release' })).toHaveCount(0)
  await page.getByRole('button', { name: 'Request fresh approval' }).click()
  await expect(page.getByText('0 of 1 approvals')).toBeVisible()

  owner = false
  await page.reload()
  await page.getByRole('button', { name: 'Reject release' }).click()
  const rejection = page.getByRole('dialog')
  await expect(rejection.getByRole('button', { name: 'Reject deployment' })).toBeDisabled()
  await rejection.getByLabel('Reason for rejection').fill('Missing smoke test')
  await rejection.getByRole('button', { name: 'Reject deployment' }).click()
  await expect(page.getByText('Deployment rejected', { exact: true })).toBeVisible()
  await expect(page.getByRole('button', { name: 'Approve release' })).toHaveCount(0)
  await page.goto('/projects/groups/alpha#approval-history-panel')
  await expect(page.getByRole('button', { name: 'Approval history', exact: true })).toHaveAttribute('aria-expanded', 'true')
  const history = page.getByRole('list', { name: 'Deployment review activity' })
  await expect(history.getByText('Missing smoke test')).toBeVisible()
  await expect(history.getByText('admin')).toBeVisible()
  await page.getByRole('button', { name: 'Load older activity' }).click()
  await expect(history.getByText('Docker/Compose release approved')).toBeVisible()
  await history.getByText('CheckGate flags at approval', { exact: true }).click()
  await expect(history.getByText('Disabled → Enabled', { exact: true })).toBeVisible()
  await page.getByRole('button', { name: 'Approval history', exact: true }).click()
  await expect(history).toHaveCount(0)
})
