import { expect, test } from './fixtures'

const bootstrap = {
  configured: true,
  product: 'DEEPLOi',
  version: '1.0.0',
  public_url: 'https://deploy.example.test',
  defaults: { host_address: '192.0.2.10', port_start: 22000, port_end: 22999 },
}

async function mockDashboard(page, configured = true, demoMode = false) {
  await page.route('**/api/bootstrap', (route) => route.fulfill({ json: { ...bootstrap, configured, demo_mode: demoMode } }))
  await page.route('**/api/auth/me', (route) => route.fulfill({ json: { user: { id: 'owner-1', username: 'owner', role: 'owner' }, csrf_token: 'test-csrf' } }))
  await page.route('**/api/demo/session', (route) => route.fulfill({ json: { user: { id: 'demo-owner', username: 'demo', role: 'owner' }, csrf_token: 'test-csrf' } }))
  await page.route('**/api/dashboard', (route) => route.fulfill({ json: { counts: { projects: 1, active_deployments: 1, failed_jobs: 0, running_jobs: 0, connected_clusters: 0 }, recent_releases: [] } }))
  await page.route('**/api/diagnostics', (route) => route.fulfill({ json: { ready: true, database: { available: true }, worker: { available: true }, dependencies: [], public_url: bootstrap.public_url, host_address: bootstrap.defaults.host_address, port_range: { start: 22000, end: 22999 } } }))
  await page.route('**/api/events', (route) => route.fulfill({ status: 200, contentType: 'text/event-stream', body: '' }))
  await page.route('**/api/docker-destinations', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/docker-capacity', (route) => route.fulfill({ json: { observed_at: new Date().toISOString(), items: [{ id: 'local', name: demoMode ? 'Simulated Docker Engine' : 'This DEEPLOi host', context_name: null, advertised_address: '192.0.2.10', status: 'connected', metrics: { available: true, summary: { container_count: 3, cpu_percent: 18.6, memory_used_bytes: 872_415_232, network_rx_bytes: 18_874_368, network_tx_bytes: 7_340_032, block_read_bytes: 42_991_616, block_write_bytes: 121_634_816, pids: 47 }, storage: [{ type: 'Images', size_bytes: 4_800_000_000 }], items: [{ name: 'studio-api', cpu_percent: 8.2, memory_percent: 28 }] } }] } }))
  await page.route('**/api/environments', (route) => route.fulfill({ json: { items: [] } }))
}

async function expectDialogToFit(dialog) {
  const body = dialog.locator(':scope > .scroll-cue')
  await expect(body).toBeVisible()
  expect(await body.evaluate((element) => element.scrollWidth - element.clientWidth)).toBe(0)
}

test('Portainer stack review shows a read-only migration checklist', async ({ page }) => {
  await mockDashboard(page)
  for (const resource of ['projects', 'deployments', 'routes', 'clusters']) {
    await page.route(`**/api/${resource}`, (route) => route.fulfill({ json: { items: [] } }))
  }
  await page.route('**/api/traffic', (route) => route.fulfill({ json: { routes: [] } }))
  const compose = 'services:\n  app:\n    image: example/app:latest'
  await page.route('**/api/compose/review', async (route) => {
    expect(route.request().postDataJSON()).toEqual({ compose, supplied_variables: ['APP_PORT'] })
    await route.fulfill({ json: {
      services: [{ name: 'app', ports: ['8088:8080'], bind_mounts: ['/srv/app:/data'],
        named_volumes: [], notes: ['Plan a data copy.'] }],
      variables_to_check: ['APP_SECRET'],
      stack_notes: [],
    } })
  })
  await page.goto('/applications')
  await page.getByRole('button', { name: 'Review Portainer stack' }).click()
  const dialog = page.getByRole('dialog', { name: 'Review a Portainer stack' })
  await dialog.getByLabel('Compose YAML').fill(compose)
  await dialog.getByLabel('Variables already available').fill('APP_PORT')
  await dialog.getByRole('button', { name: 'Review stack' }).click()
  const checklist = dialog.getByRole('region', { name: 'Stack migration checklist' })
  await expect(checklist).toContainText('8088:8080')
  await expect(checklist).toContainText('/srv/app:/data')
  await expect(checklist).toContainText('APP_SECRET')
  await dialog.getByRole('button', { name: 'Close' }).click()
  await expect(dialog).toHaveCount(0)
})

test('an authenticated owner can open the operations dashboard', async ({ page }) => {
  await mockDashboard(page)
  await page.goto('/dashboard')
  await expect(page.getByRole('heading', { name: 'Overview', exact: true })).toBeVisible()
  const navigation = page.getByRole('complementary', { name: 'Primary navigation' })
  await expect(navigation).toContainText('Applications')
  await expect(navigation.getByText('v1.0.0')).toBeVisible()
})

test('Changelog keeps individual read state and badges newly published entries', async ({ page }) => {
  await page.clock.install()
  await mockDashboard(page)
  const older = { id: 'release3', title: 'DEEPLOi v3.0.0', publishedAt: '2026-12-05T08:25:44Z' }
  const previous = { id: 'release35', title: 'DEEPLOi v3.5.0', publishedAt: '2026-12-06T08:25:44Z' }
  const latest = { id: 'release4', title: 'DEEPLOi v4.0.0', excerpt: 'A new Local k3s workflow.', publishedAt: '2026-12-07T08:25:44Z' }
  let entries = [latest, previous, older]
  let entryRequests = 0
  await page.addInitScript((marker) => {
    const key = 'deplj-changelog-seen:owner-1'
    if (!localStorage.getItem(key)) localStorage.setItem(key, marker)
  }, `${older.publishedAt}|${older.id}`)
  await page.route('**/api/changelog', (route) => route.fulfill({ json: entries }))
  await page.route('**/api/changelog/release4', (route) => {
    entryRequests += 1
    return route.fulfill({ json: { content: '## Local k3s\n\n- Added encrypted backups.\n\n<div>Raw HTML</div>' } })
  })
  await page.goto('/dashboard')

  const unread = page.getByRole('button', { name: 'Open changelog, new entries', exact: true })
  const trigger = page.getByRole('button', { name: 'Open changelog', exact: true })
  const dialog = page.getByRole('dialog', { name: 'Changelog' })
  const markLatest = dialog.getByRole('button', { name: 'Mark as read — DEEPLOi v4.0.0', exact: true })
  const unmarkLatest = dialog.getByRole('button', { name: 'Mark as unread — DEEPLOi v4.0.0', exact: true })
  const markPrevious = dialog.getByRole('button', { name: 'Mark as read — DEEPLOi v3.5.0', exact: true })
  const markAll = dialog.getByRole('button', { name: 'Mark all as read', exact: true })

  await unread.click()
  await expect(dialog.getByRole('button', { name: 'Mark as unread — DEEPLOi v3.0.0', exact: true })).toBeVisible()
  expect(entryRequests).toBe(0)
  await dialog.getByText('Release notes for DEEPLOi v4.0.0', { exact: true }).click()
  await expect(dialog.getByText('Added encrypted backups.')).toBeVisible()
  await expect(dialog.getByRole('link', { name: 'Permalink for DEEPLOi v4.0.0' }))
    .toHaveAttribute('href', '/projects?changelog=release4')
  await expect(dialog.getByText('Raw HTML')).toHaveCount(0)
  await expect(dialog.getByRole('link', { name: 'Open in Changerawr' }))
    .toHaveAttribute('href', 'https://changelog.k14net.org/changelog/cmx8y47lk000anv9te5z7h1bv')

  await markLatest.click()
  await expect(unmarkLatest).toBeFocused()
  await expect(markPrevious).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(dialog).toHaveCount(0)
  await expect(unread).toBeFocused()
  await page.reload()
  await unread.click()
  await expect(unmarkLatest).toBeVisible()
  await expect(markPrevious).toBeVisible()

  const allEntries = dialog.getByRole('button', { name: 'All entries', exact: true })
  const unreadFilter = dialog.getByRole('button', { name: /^Unread \d+$/ })
  await expect(allEntries).toHaveAttribute('aria-pressed', 'true')
  await expect(unreadFilter).toHaveText('Unread 1')
  await unreadFilter.click()
  await expect(unreadFilter).toHaveAttribute('aria-pressed', 'true')
  await expect(unmarkLatest).toHaveCount(0)
  await expect(markPrevious).toBeVisible()

  await markPrevious.focus()
  await page.keyboard.press('Enter')
  await expect(unreadFilter).toBeFocused()
  await expect(unreadFilter).toHaveText('Unread 0')
  await expect(dialog.getByRole('status')).toHaveText('You’re all caught up. There are no unread entries.')
  await expect(markAll).toBeDisabled()

  await allEntries.click()
  await unmarkLatest.click()
  await expect(markLatest).toBeFocused()
  await unreadFilter.click()
  await expect(markLatest).toBeVisible()
  await markAll.click()
  await expect(markAll).toBeDisabled()
  await expect(markLatest).toHaveCount(0)
  await dialog.getByRole('button', { name: 'Close', exact: true }).click()
  await expect(trigger).toBeVisible()
  await page.setViewportSize({ width: 320, height: 800 })
  await expect(trigger).toBeInViewport({ ratio: 1 })
  await expect(page.getByRole('button', { name: 'Open navigation' })).toBeInViewport({ ratio: 1 })

  entries = [{ id: 'release5', title: 'DEEPLOi v4.1.0', publishedAt: '2026-12-08T08:25:44Z' }, ...entries]
  await page.clock.fastForward(15 * 60_000)
  await expect(unread).toBeInViewport({ ratio: 1 })
  await unread.click()
  await expect(dialog.getByRole('button', { name: 'Mark as read — DEEPLOi v4.1.0', exact: true })).toBeVisible()
  await expect(unmarkLatest).toBeVisible()
})

test('a changelog permalink loads an entry outside the recent feed', async ({ page }) => {
  await mockDashboard(page)
  await page.route('**/api/changelog/older', (route) => route.fulfill({
    json: { title: 'DEEPLOi v1.0.0', content: ['The first release.', '', '```sh', 'example/'.repeat(40), '```'].join('\n') },
  }))
  await page.setViewportSize({ width: 320, height: 480 })
  await page.goto('/dashboard?keep=1&changelog=older')
  const dialog = page.getByRole('dialog', { name: 'DEEPLOi v1.0.0' })
  await expect(dialog.getByText('The first release.')).toBeVisible()
  await expect(dialog.locator('pre')).toBeVisible()
  await expectDialogToFit(dialog)
  await dialog.getByRole('button', { name: 'Close', exact: true }).click()
  await expect(dialog).toHaveCount(0)
  await expect(page).toHaveURL(/dashboard\?keep=1$/)
})

test('Report a bug opens the public GitHub form with only the DEEPLOi version prefilled', async ({ page }) => {
  await mockDashboard(page)
  await page.goto('/dashboard?private=example')
  const report = page.getByRole('link', { name: 'Report a bug' })
  await expect(report).toBeVisible()
  await expect(report).toHaveAttribute('target', '_blank')
  const url = new URL(await report.getAttribute('href'))
  expect(url.origin + url.pathname).toBe('https://github.com/archways404/DEEPLOi/issues/new')
  expect(Object.fromEntries(url.searchParams)).toEqual({ template: 'bug-report.yml', version: '1.0.0' })

  await page.setViewportSize({ width: 320, height: 800 })
  await page.getByRole('button', { name: 'Open navigation' }).click()
  await expect(report).toBeVisible()
})

test('a fresh workspace offers guided deployment', async ({ page }) => {
  await mockDashboard(page)
  await page.route('**/api/dashboard', (route) => route.fulfill({ json: {
    counts: { projects: 0, active_deployments: 0, failed_jobs: 0, connected_clusters: 0 },
    recent_releases: [],
  } }))
  await page.goto('/dashboard')
  await page.getByRole('link', { name: 'Start deployment' }).click()
  await expect(page.getByRole('heading', { name: 'Deploy your first app' })).toBeVisible()
})

test('a fresh workspace deploys the reviewed sample and shows only its active endpoint', async ({ page }) => {
  await mockDashboard(page)
  const digest = 'b5047b9b76845eac124358373c6852377c52e4b05834a47647e955dd91cb8f1e'
  const image = `docker.io/nginxinc/nginx-unprivileged@sha256:${digest}`
  const strategy = { kind: 'image', image, runtime_port: 8080 }
  const project = { id: 'sample', name: 'Nginx sample', slug: 'nginx-sample', repository: { provider: 'oci' }, source_strategy: strategy }
  let status = 'ready'
  await page.route('**/api/dashboard', (route) => route.fulfill({ json: {
    counts: { projects: 0, active_deployments: 0, failed_jobs: 0, connected_clusters: 0 },
    recent_releases: [],
  } }))
  await page.route('**/api/projects', (route) => {
    expect(route.request().method()).toBe('POST')
    expect(route.request().postDataJSON()).toMatchObject({
      name: 'Nginx sample',
      source_strategy: strategy,
      initial_environment: { slug: 'sample', branch_pattern: 'image', trigger_mode: 'manual', auto_deploy: false, health_path: '/' },
    })
    return route.fulfill({ status: 201, json: { ...project, initial_environment_id: 'sample-env' } })
  })
  await page.route('**/api/projects/sample', (route) => route.fulfill({ json: project }))
  await page.route('**/api/projects/sample/environments', (route) => route.fulfill({
    json: { items: [{ id: 'sample-env', name: 'Sample', runtime_engine: 'docker' }] },
  }))
  await page.route('**/api/projects/sample/releases', (route) => {
    if (route.request().method() === 'GET') return route.fulfill({ json: { items: [] } })
    expect(route.request().postDataJSON()).toMatchObject({ environment_id: 'sample-env', commit_sha: digest })
    return route.fulfill({ status: 202, json: { id: 'release-sample' } })
  })
  await page.route('**/api/releases/release-sample', (route) => route.fulfill({ json: {
    release: { id: 'release-sample', commit_sha: digest, status, image_source: true, environment_name: 'Sample' },
    events: [], jobs: [], job_events: [],
  } }))
  await page.route('**/api/releases/release-sample/comparison', (route) => route.fulfill({ json: {} }))
  await page.route('**/api/releases/release-sample/promote', (route) => {
    expect(route.request().method()).toBe('POST')
    status = 'active'
    return route.fulfill({ status: 202, json: { job_id: 'promotion' } })
  })
  await page.route('**/api/deployments', (route) => route.fulfill({ json: { items: [
    { id: 'unrelated', release_id: 'other', active: true },
    { id: 'sample-live', release_id: 'release-sample', active: true },
  ] } }))
  await page.route('**/api/deployments/sample-live', (route) => route.fulfill({ json: {
    services: [{ name: 'app', host_address: '192.0.2.10', host_port: 22001 }],
  } }))

  await page.goto('/dashboard')
  await page.getByRole('link', { name: 'Try a sample app' }).click()
  await expect(page.getByRole('heading', { name: 'Review import' })).toBeVisible()
  await expect(page.getByText('Readiness path')).toBeVisible()
  await page.getByRole('button', { name: 'Import sample app' }).click()
  await page.getByRole('button', { name: 'Queue sample deployment' }).click()
  await expect(page.getByRole('link', { name: 'Open sample app' })).toHaveCount(0)
  await page.getByRole('button', { name: 'Promote', exact: true }).click()
  await expect(page.getByRole('link', { name: 'Open sample app' })).toHaveAttribute('href', 'http://192.0.2.10:22001/')
})

test('the public sample walkthrough simulates readiness and promotion without an API write', async ({ page }) => {
  await mockDashboard(page)
  await page.route('**/api/bootstrap', (route) => route.fulfill({ json: { ...bootstrap, public_demo: true, demo_mode: true } }))
  await page.goto('/dashboard')
  const writes = []
  page.on('request', (request) => {
    const path = new URL(request.url()).pathname
    if (path.startsWith('/api/') && path !== '/api/demo/session' && request.method() !== 'GET') writes.push(path)
  })
  await page.getByText('Guided walkthroughs', { exact: true }).click()
  await page.getByRole('link', { name: 'Try a sample app' }).click()
  await expect(page.getByRole('heading', { name: 'Review import' })).toBeVisible()
  await page.getByRole('button', { name: 'Simulate readiness check' }).click()
  await expect(page.getByText('Simulated readiness check passed.')).toBeVisible()
  await page.getByRole('button', { name: 'Simulate promotion' }).click()
  await expect(page.getByText('Simulated deployment is active.')).toBeVisible()
  expect(writes).toEqual([])
})

test('the deployment guide pins the branch of the chosen environment', async ({ page }) => {
  await mockDashboard(page)
  const commit = 'a'.repeat(40)
  const project = { id: 'guided', name: 'Guide', slug: 'guide', repository: { provider: 'github', owner: 'demo', name: 'repo' }, source_strategy: { kind: 'dockerfile' } }
  await page.route('**/api/projects/guided', (route) => route.fulfill({ json: project }))
  await page.route('**/api/clusters', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/projects/guided/environments', (route) => route.fulfill({ json: { items: [
    { id: 'dev-env', name: 'Development', auto_deploy: true, branch_pattern: 'dev' },
    { id: 'prod-env', name: 'Production', approval_required: true, branch_pattern: 'main' },
  ] } }))
  await page.route('**/api/environments/prod-env/effective-variables', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/environments/prod-env/branch-head', (route) => route.fulfill({ json: { commit_sha: commit } }))
  await page.route('**/api/projects/guided/releases', (route) => {
    if (route.request().method() === 'GET') return route.fulfill({ json: { items: [] } })
    expect(route.request().postDataJSON()).toMatchObject({ environment_id: 'prod-env', commit_sha: commit })
    return route.fulfill({ status: 202, json: { id: 'release-1' } })
  })
  await page.route('**/api/releases/release-1', (route) => route.fulfill({ json: {
    release: { id: 'release-1', commit_sha: commit, status: 'queued', trigger_kind: 'manual', environment_name: 'Production' },
    events: [], jobs: [], job_events: [],
  } }))

  await page.goto('/projects/guided/environments?guide=true&environment=prod-env')
  await expect(page.getByRole('heading', { name: 'Configure Production' })).toBeVisible()
  await expect(page.getByRole('link', { name: 'Set variables' })).toHaveAttribute('href', '/projects/guided/secrets?guide=true&environment=prod-env')
  await page.getByRole('link', { name: 'Continue to release' }).click()
  await page.getByRole('button', { name: 'Queue release' }).click()
  const dialog = page.getByRole('dialog', { name: 'Queue an immutable release' })
  await expect(dialog.getByRole('radio', { name: 'Production' })).toBeChecked()
  await dialog.getByRole('button', { name: 'Use branch head (main)' }).click()
  await expect(dialog.getByRole('textbox', { name: 'Full commit SHA' })).toHaveValue(commit)
  await dialog.getByRole('button', { name: 'Queue release' }).click()
  await expect(page.getByRole('link', { name: 'Open deployments and logs' })).toHaveAttribute('href', '/projects/guided/logs')
})

test('the create-project dialog closes from the backdrop and returns focus', async ({ page }) => {
  await mockDashboard(page)
  await page.route('**/api/projects', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/project-groups', (route) => route.fulfill({ json: { items: [] } }))

  await page.goto('/projects')
  const create = page.getByRole('button', { name: 'Create project', exact: true })
  await create.click()
  const dialog = page.getByRole('dialog', { name: 'Create project' })
  await expect(dialog.getByRole('textbox', { name: 'Project name' })).toBeVisible()
  await expectDialogToFit(dialog)
  await expect(dialog.getByRole('button', { name: 'Close dialog' })).toHaveCount(0)
  await dialog.getByRole('heading', { name: 'Create project' }).click()
  await expect(dialog).toBeVisible()
  await page.mouse.click(5, 5)
  await expect(dialog).toHaveCount(0)
  await expect(create).toBeFocused()
})

test('sign-in restores a protected URL after refreshing the login page', async ({ page }) => {
  await mockDashboard(page)
  await page.route('**/api/auth/me', (route) => route.fulfill({ status: 401, json: {} }))
  await page.route('**/api/auth/login', (route) => route.fulfill({ json: {
    user: { id: 'owner-1', username: 'owner', role: 'owner' }, csrf_token: 'test-csrf',
  } }))
  await page.route('**/api/audit', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/jobs', (route) => route.fulfill({ json: { items: [] } }))

  await page.goto('/activity?focus=job-1#durable-work-heading')
  await expect(page).toHaveURL(/\/login$/)
  await page.reload()
  await page.getByLabel('Username').fill('owner')
  await page.getByLabel('Password').fill('test-only-password')
  await page.getByRole('button', { name: 'Sign in' }).click()
  await expect(page).toHaveURL(/\/activity\?focus=job-1#durable-work-heading$/)
  await expect(page.getByRole('heading', { name: 'Durable work', exact: true })).toBeVisible()
})

test('public demo visitors can simulate a release without a deployment request', async ({ page }) => {
  await mockDashboard(page, true, true)
  await page.route('**/api/bootstrap', (route) => route.fulfill({ json: { ...bootstrap, demo_mode: true, public_demo: true } }))
  await page.route('**/api/dashboard', (route) => route.fulfill({ json: {
    demo_mode: true,
    counts: { projects: 1, active_deployments: 1, failed_jobs: 0, running_jobs: 0, connected_clusters: 0 },
    recent_releases: [{
      id: 'demo-release-candidate', project_id: 'demo-project-web', project_name: 'Launchpad',
      environment_name: 'Production', status: 'ready', commit_sha: '8f4c2e93', created_at: '2026-01-01T10:00:00Z',
    }],
  } }))
  const mutations = []
  page.on('request', (request) => {
    const path = new URL(request.url()).pathname
    if (path.startsWith('/api/') && request.method() !== 'GET' && path !== '/api/demo/session') {
      mutations.push(path)
    }
  })

  await page.goto('/dashboard')
  await page.getByText('Guided walkthroughs', { exact: true }).click()
  const simulator = page.getByRole('region', { name: 'Release simulator' })
  const candidate = page.getByRole('link', { name: /Launchpad.*Production/ })
  await expect(simulator.getByRole('status')).toContainText('Candidate ready')
  await simulator.getByRole('button', { name: 'Simulate promotion' }).click()
  await expect(simulator.getByRole('status')).toContainText('Candidate promoted')
  await expect(candidate).toContainText(/active/i)
  await simulator.getByRole('button', { name: 'Simulate build failure' }).click()
  await expect(simulator.getByRole('status')).toContainText('Build failed')
  await expect(candidate).toContainText(/failed/i)
  await simulator.getByRole('button', { name: 'Reset scenario' }).click()
  await expect(simulator.getByRole('status')).toContainText('Candidate ready')
  await expect(candidate).toContainText(/ready/i)
  expect(mutations).toEqual([])
})

test('the command center navigates and starts real workflows from the keyboard', async ({ page }) => {
  await mockDashboard(page)
  await page.route('**/api/projects', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/deployments', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/routes', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/clusters', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/traffic', (route) => route.fulfill({ json: { in_flight: 0, total_requests: 0, recent: [] } }))

  await page.goto('/dashboard')
  await expect(page.getByRole('heading', { name: 'Overview', exact: true })).toBeVisible()
  await page.keyboard.press('Control+k')
  const palette = page.getByRole('dialog', { name: 'Command center' })
  await expect(palette).toBeVisible()
  await page.getByLabel('Search commands').fill('deploy application')
  await page.getByLabel('Search commands').press('Enter')
  await expect(page).toHaveURL(/\/applications\?deploy=true/)
  await expect(page.getByRole('dialog', { name: 'Deploy an application' })).toBeVisible()
})

test('applications stay unified across Docker and Kubernetes runtimes', async ({ page }) => {
  await mockDashboard(page)
  await page.route('**/api/projects', (route) => route.fulfill({ json: { items: [{ id: 'project-1', name: 'Studio', description: 'Customer application', status: 'active', environment_count: 2, updated_at: new Date().toISOString(), repository: { owner: 'northstar', name: 'studio' }, source_strategy: { kind: 'compose' } }] } }))
  await page.route('**/api/deployments', (route) => route.fulfill({ json: { items: [{ id: 'deployment-1', project_id: 'project-1', project_name: 'Studio', environment_name: 'Production', runtime_name: 'studio-production', engine: 'docker', service_count: 3, status: 'active', active: true, updated_at: new Date().toISOString() }] } }))
  await page.route('**/api/routes', (route) => route.fulfill({ json: { items: [{ id: 'route-1', domain: 'studio.example.test', path: '/', tls_mode: 'managed', protection_mode: 'public', project_name: 'Studio', status: 'active' }] } }))
  await page.route('**/api/clusters', (route) => route.fulfill({ json: { items: [{ id: 'cluster-1', name: 'Edge k3s', provider: 'k3s', status: 'connected' }] } }))
  await page.route('**/api/clusters/cluster-1/applications', (route) => route.fulfill({ json: { items: [{ id: 'application-1', application: 'payments', namespace: 'payments-prod', status: 'ready', components: [{ name: 'api' }, { name: 'database' }], updated_at: new Date().toISOString() }] } }))
  await page.route('**/api/clusters/cluster-1/overview?*', (route) => route.fulfill({ json: { workloads: [] } }))
  await page.route('**/api/traffic', (route) => route.fulfill({ json: { in_flight: 1, total_requests: 84, recent: [{ id: 'one', duration_ms: 4.2 }, { id: 'two', duration_ms: 7.8 }, { id: 'three', duration_ms: 3.1 }] } }))

  await page.goto('/applications')
  await expect(page.getByRole('heading', { name: 'Applications', exact: true })).toBeVisible()
  await expect(page.getByRole('button', { name: /Studio/ })).toBeVisible()
  await expect(page.getByRole('button', { name: /payments/ })).toBeVisible()
  await page.getByRole('button', { name: /Studio/ }).click()
  await expect(page.getByText('studio.example.test/')).toBeVisible()
  await page.getByRole('button', { name: 'Deploy application' }).click()
  await expect(page.getByRole('dialog', { name: 'Deploy an application' })).toContainText('A cluster is optional.')
  await expect(page.getByRole('link', { name: /Docker Compose/ })).toHaveAttribute('href', '/projects/import?strategy=compose')
  await expect(page.getByRole('link', { name: /Container image/ })).toHaveAttribute('href', '/projects/import?strategy=image')
  await expect(page.getByRole('button', { name: 'Close dialog', exact: true })).toHaveCount(0)
  await page.mouse.click(5, 5)
  await expect(page.getByRole('dialog', { name: 'Deploy an application' })).toHaveCount(0)
  await page.getByRole('button', { name: 'Runtime All runtimes' }).click()
  await page.getByRole('option', { name: /^Kubernetes/ }).getByRole('button').click()
  await expect(page.getByRole('button', { name: 'Runtime Kubernetes' })).toBeVisible()
  await page.getByRole('textbox', { name: 'Search applications' }).fill('payments-prod')
  await page.getByRole('button', { name: /payments/ }).click()
  await expect(page).toHaveURL((url) => url.searchParams.get('runtime') === 'kubernetes'
    && url.searchParams.get('q') === 'payments-prod'
    && url.searchParams.get('application') === 'cluster:application-1')
  await page.reload()
  await expect(page.getByRole('textbox', { name: 'Search applications' })).toHaveValue('payments-prod')
  await expect(page.getByRole('button', { name: 'Runtime Kubernetes' })).toBeVisible()
  await expect(page.getByRole('button', { name: /payments/ })).toHaveAttribute('aria-pressed', 'true')
  await expect(page.getByRole('button', { name: /Studio/ })).toHaveCount(0)
  await page.goBack()
  await expect(page).not.toHaveURL(/application=cluster/)
})

for (const theme of ['light', 'dark']) test(`a Kubernetes image and its variables can be reviewed and applied in ${theme} mode`, async ({ page }) => {
  await page.addInitScript((theme) => localStorage.setItem('deplj-theme', theme), theme)
  await mockDashboard(page)
  for (const resource of ['projects', 'deployments', 'routes']) {
    await page.route(`**/api/${resource}`, (route) => route.fulfill({ json: { items: [] } }))
  }
  await page.route('**/api/traffic', (route) => route.fulfill({ json: { recent: [] } }))
  await page.route('**/api/clusters', (route) => route.fulfill({ json: { items: [
    { id: 'edge', name: 'Edge cluster', status: 'connected', ownership_class: 'external' },
    { id: 'home', name: 'Home cluster', status: 'connected', ownership_class: 'external' },
    { id: 'untested', name: 'Untested cluster', status: 'not_tested', ownership_class: 'external' },
  ] } }))
  for (const id of ['edge', 'home', 'untested']) {
    await page.route(`**/api/clusters/${id}/applications`, (route) => route.fulfill({ json: { items: [] } }))
    await page.route(`**/api/clusters/${id}/overview**`, (route) => route.fulfill({ json: {
      observed_at: new Date().toISOString(), namespaces: [], workloads: [], nodes: [], pods: [], issues: [],
      capacity: { metrics_available: false, detail: 'Metrics Server is unavailable' },
      summary: { nodes: { total: 0, ready: 0 }, pods: { total: 0, ready: 0, warning: 0 }, deployments: { total: 0, ready: 0 }, statefulsets: 0, daemonsets: 0, services: 0, jobs: 0, capacity: { metrics_available: false } },
    } }))
  }

  const image = `ghcr.io/example/status@sha256:${'a'.repeat(64)}`
  const reviewedDocuments = []
  const component = { name: 'app', role: 'stateless', workload: 'Deployment', replicas: 1, scaling: { mode: 'single', desired_replicas: 1 } }
  await page.route('**/api/applications/plan', (route) => {
    const { manifest } = route.request().postDataJSON()
    reviewedDocuments.push(manifest)
    return route.fulfill({ json: {
      application: 'home-status', namespace: 'home-status',
      production_ready: manifest.includes('@sha256:'),
      components: [component],
      migrations: [], warnings: [], manifest_yaml: 'kind: Deployment',
    } })
  })
  await page.route('**/api/applications/variables', (route) => {
    const { manifest, service, variables } = route.request().postDataJSON()
    expect(service).toBe('app')
    expect(variables).toEqual({ environment: { LOG_LEVEL: 'info', EMPTY: '' }, secrets: [{ env: 'API_TOKEN', secret: 'app-runtime', key: 'token' }] })
    const updated = manifest + '      environment: { LOG_LEVEL: info }\n'
    reviewedDocuments.push(updated)
    return route.fulfill({ json: {
      manifest: updated,
      plan: { application: 'home-status', namespace: 'home-status', production_ready: true, components: [component],
        component_variables: { app: variables }, migrations: [], warnings: [], manifest_yaml: 'kind: Deployment' },
    } })
  })
  let appliedDocument
  await page.route('**/api/clusters/home/applications/apply', (route) => {
    appliedDocument = route.request().postDataJSON()
    return route.fulfill({ status: 202, json: { id: 'app-1', job_id: 'job-home', status: 'queued' } })
  })

  await page.goto('/applications?deploy=true')
  await expect(page.locator('html')).toHaveAttribute('data-theme', theme)
  await page.getByRole('link', { name: /Image on Kubernetes/ }).click()
  const planner = page.getByRole('dialog', { name: 'Plan and apply an application' })
  const apply = planner.getByRole('button', { name: 'Apply to cluster' })
  const validate = planner.getByRole('button', { name: 'Validate and render' })
  const clusterPicker = planner.getByRole('button', { name: /Target cluster Edge cluster/ })
  await clusterPicker.click()
  await expect(planner.getByRole('option', { name: 'Home cluster' })).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(planner.getByRole('listbox')).toHaveCount(0)
  await expect(clusterPicker).toBeFocused()
  await clusterPicker.click()
  await expect(planner.getByRole('option', { name: 'Untested cluster' })).toHaveCount(0)
  await planner.getByRole('option', { name: 'Home cluster' }).getByRole('button').click()
  await expect(apply).toBeDisabled()
  await planner.getByRole('textbox', { name: 'Application name', exact: true }).fill('home-status')
  await planner.getByRole('textbox', { name: /^Container image/ }).fill('ghcr.io/example/status:latest')
  await planner.getByRole('spinbutton', { name: /^Container port/ }).fill('8080')
  await validate.click()
  await expect(planner.getByText('Valid application plan')).toBeVisible()
  await expect(apply).toBeDisabled()
  await planner.getByRole('textbox', { name: /^Container image/ }).fill(image)
  await expect(planner.getByText('Valid application plan')).toHaveCount(0)
  await validate.click()
  await expect(apply).toBeEnabled()
  expect(reviewedDocuments.at(-1)).toContain('namespace: "home-status"')
  expect(reviewedDocuments.at(-1)).toContain(`image: "${image}"`)
  expect(reviewedDocuments.at(-1)).toContain('containerPort: 8080')
  expect(reviewedDocuments.at(-1)).not.toContain('public:')
  await planner.getByRole('button', { name: 'Edit manifest' }).click()
  const editor = planner.getByRole('textbox', { name: /^deplj.yaml/ })
  await expect(editor).toHaveValue(reviewedDocuments.at(-1))
  await editor.fill(reviewedDocuments.at(-1).replace('8080', '8081'))
  await expect(apply).toBeDisabled()
  await validate.click()
  await planner.getByRole('button', { name: 'Edit variables for app' }).click()
  const variables = planner.getByRole('form', { name: 'Variables for app' })
  await expect(variables).toBeFocused()
  await variables.getByRole('button', { name: 'Add plain value' }).click()
  await variables.getByRole('group', { name: 'Plain value 1' }).getByRole('textbox', { name: 'Variable name' }).fill('LOG_LEVEL')
  await variables.getByRole('textbox', { name: 'Value', exact: true }).fill('debug')
  await variables.getByRole('button', { name: 'Add Secret reference' }).click()
  const secret = variables.getByRole('group', { name: 'Secret reference 2' })
  const secretVariable = secret.getByRole('textbox', { name: 'Variable name' })
  await secretVariable.fill('LOG_LEVEL')
  const update = variables.getByRole('button', { name: 'Update plan' })
  await expect(update).toBeDisabled()
  await secretVariable.fill('API_TOKEN')
  await secret.getByRole('textbox', { name: 'Secret name' }).fill('app-runtime')
  await secret.getByRole('textbox', { name: 'Secret key' }).fill('token')
  await variables.getByRole('button', { name: 'Import .env' }).click()
  const contents = variables.getByLabel('.env contents')
  const importButton = variables.getByRole('button', { name: 'Import variables' })
  await contents.fill('API_TOKEN=plain')
  await expect(variables.getByText(/API_TOKEN is already a Kubernetes Secret reference/)).toBeVisible()
  await expect(importButton).toBeDisabled()
  await contents.fill('LOG_LEVEL=info\nEMPTY=')
  await expect(variables.getByText('1 new, 1 to replace')).toBeVisible()
  await importButton.click()
  await expect(variables.getByRole('group', { name: 'Plain value 1' }).getByRole('textbox', { name: 'Value', exact: true })).toHaveValue('info')
  await expect(variables.getByRole('button', { name: 'Import .env' })).toBeFocused()
  await expect(apply).toBeDisabled()
  await update.click()
  await expect(planner.getByRole('button', { name: 'Edit variables for app' })).toBeFocused()
  await expect(planner.getByText('LOG_LEVEL, EMPTY, API_TOKEN')).toBeVisible()
  await apply.click()
  await expect(planner.getByRole('status')).toContainText('Application queued')
  await expect(planner.getByRole('status')).toContainText('Home cluster')
  expect(appliedDocument).toEqual({ manifest: reviewedDocuments.at(-1), environment_id: null })
})

test('the Kubernetes image planner leads to cluster connection when no cluster exists', async ({ page }) => {
  await mockDashboard(page)
  await page.route('**/api/clusters', (route) => route.fulfill({ json: { items: [] } }))

  await page.goto('/clusters')
  await page.getByRole('button', { name: 'Plan application', exact: true }).click()
  const planner = page.getByRole('dialog', { name: 'Plan and apply an application' })
  await expect(planner.getByRole('button', { name: 'Apply to cluster' })).toBeDisabled()
  await planner.getByRole('button', { name: 'Connect cluster' }).click()
  await expect(page.getByRole('dialog', { name: 'Connect a Kubernetes control plane' })).toBeVisible()
})

test('an environment selects one runtime and binds Kubernetes plans to its cluster and namespace', async ({ page }) => {
  await mockDashboard(page, true, true)
  let runtimeEngine = 'docker'
  let placementPayload
  let applyPayload
  const project = { id: 'project-1', slug: 'studio', name: 'Studio', description: 'Customer application', status: 'active', repository: { provider: 'github', owner: 'northstar', name: 'studio', clone_url: 'https://github.com/northstar/studio.git', default_branch: 'main', private: false }, source_strategy: { kind: 'dockerfile', context: '.', dockerfile: 'Dockerfile', runtime_port: 3000 } }
  const environment = () => ({ id: 'environment-1', project_id: 'project-1', project_name: 'Studio', project_slug: 'studio', name: 'Production', slug: 'production', branch_pattern: 'main', trigger_mode: 'push', auto_deploy: false, approval_required: true, preview_policy: 'candidate', health_path: '/health', readiness_timeout_seconds: 120, retention_count: 5, resource_limits: {}, runtime_engine: runtimeEngine, docker_destination_id: null, docker_destination_name: null, cluster_id: runtimeEngine === 'kubernetes' ? 'cluster-1' : null, cluster_name: runtimeEngine === 'kubernetes' ? 'Edge k3s' : null, cluster_status: runtimeEngine === 'kubernetes' ? 'connected' : null, cluster_ownership_class: runtimeEngine === 'kubernetes' ? 'external' : null, cluster_distribution: runtimeEngine === 'kubernetes' ? 'k3s' : null, kubernetes_namespace: runtimeEngine === 'kubernetes' ? 'studio-production' : null })
  await page.route('**/api/projects/project-1', (route) => route.fulfill({ json: project }))
  await page.route('**/api/projects/project-1/environments', (route) => route.fulfill({ json: { items: [environment()] } }))
  await page.route('**/api/projects/project-1/releases', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/environments/environment-1', async (route) => {
    placementPayload = route.request().postDataJSON()
    runtimeEngine = placementPayload.runtime_engine
    return route.fulfill({ json: { id: 'environment-1' } })
  })
  await page.route('**/api/environments', (route) => route.fulfill({ json: { items: [environment()] } }))
  await page.route('**/api/clusters', (route) => route.fulfill({ json: { demo_mode: true, items: [{ id: 'cluster-1', name: 'Edge k3s', provider: 'kubernetes', ownership_class: 'external', distribution: 'k3s', status: 'connected', node_count: 1 }] } }))
  await page.route('**/api/clusters/cluster-1/applications', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/clusters/cluster-1/overview**', (route) => route.fulfill({ json: { observed_at: new Date().toISOString(), summary: { nodes: { total: 1, ready: 1 }, pods: { total: 0, ready: 0, warning: 0 }, deployments: { total: 0, ready: 0 }, statefulsets: 0, daemonsets: 0, services: 0, jobs: 0 }, capacity: { metrics_available: false, detail: 'Not installed' }, namespaces: [], workloads: [], issues: [] } }))
  await page.route('**/api/applications/plan', (route) => route.fulfill({ json: { application: 'studio', namespace: 'studio-production', production_ready: false, isolation: { service_account: 'studio-runtime', automount_service_account_token: false, rbac: 'No Kubernetes API permissions', resource_quota: { pods: 4, 'count/deployments.apps': 1 }, container_defaults: { cpu_request: '100m', memory_request: '128Mi', cpu_limit: '2', memory_limit: '1Gi' }, network_policy: { ingress: 'Same application; declared public ports accept routed traffic', egress: 'Unrestricted for external databases, caches, object storage, and APIs', public_components: ['web'] }, secret_dependencies: [{ name: 'studio-runtime', keys: ['api-token'] }] }, components: [{ name: 'web', role: 'stateless', workload: 'Deployment', replicas: 1, scaling: { mode: 'single', desired_replicas: 1, min_replicas: 1, max_replicas: 1 }, update_behavior: 'rolling update' }], migrations: [], warnings: ['mutable test image'], manifest_yaml: 'apiVersion: apps/v1\nkind: Deployment' } }))
  await page.route('**/api/clusters/cluster-1/applications/apply', (route) => { applyPayload = route.request().postDataJSON(); return route.fulfill({ status: 202, json: { id: 'application-1', job_id: 'job-1', status: 'queued' } }) })

  await page.goto('/projects/project-1/environments')
  await expect(page.getByText('Docker / Compose')).toBeVisible()
  await page.getByRole('button', { name: 'Configure placement' }).click()
  const placementDialog = page.getByRole('dialog', { name: 'Configure runtime placement' })
  await placementDialog.getByRole('button', { name: /Runtime Docker \/ Compose/ }).click()
  await placementDialog.getByRole('option', { name: /Kubernetes Connected cluster/ }).getByRole('button').click()
  await placementDialog.getByRole('button', { name: /Kubernetes cluster Choose an option/ }).click()
  await placementDialog.getByRole('option', { name: /Edge k3s external · k3s/ }).getByRole('button').click()
  await placementDialog.getByLabel('Dedicated namespace').fill('studio-production')
  await placementDialog.getByRole('button', { name: 'Save placement' }).click()
  await expect.poll(() => placementPayload).toMatchObject({ runtime_engine: 'kubernetes', docker_destination_id: '', cluster_id: 'cluster-1', kubernetes_namespace: 'studio-production' })
  await expect(page.getByText('Kubernetes', { exact: true }).first()).toBeVisible()
  await expect(page.getByText('studio-production', { exact: true })).toBeVisible()
  await page.getByRole('link', { name: 'Plan application' }).click()
  const planDialog = page.getByRole('dialog', { name: 'Plan and apply an application' })
  await expect(planDialog).toContainText('Studio / Production')
  await expect(planDialog.getByRole('textbox', { name: /^deplj.yaml/ })).toHaveValue(/name: studio[\s\S]*namespace: studio-production/)
  await planDialog.getByRole('button', { name: 'Validate and render' }).click()
  await expect(planDialog.getByRole('heading', { name: 'Namespace safety plan' })).toBeVisible()
  await expect(planDialog.getByText('studio-runtime', { exact: true }).first()).toBeVisible()
  await expect(planDialog.getByText('API token mount disabled')).toBeVisible()
  await expect(planDialog.getByText(/Values are never rendered/)).toBeVisible()
  await planDialog.getByRole('button', { name: 'Apply to cluster' }).click()
  await expect.poll(() => applyPayload?.environment_id).toBe('environment-1')
  await page.goto('/projects/project-1/releases')
  await expect(page.getByText('Kubernetes environments use application plans')).toBeVisible()
  await expect(page.getByRole('link', { name: 'Plan Production' })).toHaveAttribute('href', '/clusters?plan=true&environment=environment-1&application=studio&namespace=studio-production')
  await expect(page.getByRole('button', { name: 'Queue release' })).toBeDisabled()
})

test('a deployment environment can link and unlink a verified CheckGate connection', async ({ page }) => {
  await mockDashboard(page)
  const environment = { id: 'environment-1', name: 'Production', slug: 'production', branch_pattern: 'main', runtime_engine: 'docker', trigger_mode: 'manual' }
  const link = { integration_id: 'production-flags', name: 'Production flags', status: 'connected', dashboard_url: 'https://flags.example.test/flags' }
  let linked = null
  await page.route('**/api/projects/project-1', (route) => route.fulfill({ json: { id: 'project-1', name: 'Studio', slug: 'studio', repository: { provider: 'github', owner: 'northstar', name: 'studio' } } }))
  await page.route('**/api/projects/project-1/environments', (route) => route.fulfill({ json: { items: [{ ...environment, checkgate: linked ? link : null }] } }))
  await page.route('**/api/clusters', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/integrations', (route) => route.fulfill({ json: { items: [
    { id: link.integration_id, kind: 'checkgate', name: link.name, status: 'connected', checkgate_environment_id: 'cc89a0e8-151a-4cf3-8541-07d3b12b8fc1' },
    { id: 'unverified', kind: 'checkgate', name: 'Untested flags', status: 'not_tested' },
  ] } }))
  await page.route('**/api/environments/environment-1/checkgate', (route) => {
    expect(route.request().method()).toBe('PUT')
    linked = route.request().postDataJSON().integration_id
    return route.fulfill({ status: 204 })
  })

  await page.goto('/projects/project-1/environments')
  const edit = page.getByRole('button', { name: 'CheckGate', exact: true })
  await edit.click()
  const dialog = page.getByRole('dialog', { name: 'Link CheckGate environment' })
  const select = dialog.getByRole('button', { name: /CheckGate connection/ })
  await select.press('ArrowDown')
  await expect(dialog.getByRole('option', { name: /Untested flags/ })).toHaveCount(0)
  await select.press('Enter')
  await dialog.getByRole('button', { name: 'Save link' }).click()
  await expect(dialog).toBeHidden()
  expect(linked).toBe('production-flags')
  const dashboard = page.getByRole('link', { name: /CheckGate flags for Production flags/ })
  await expect(dashboard).toHaveAttribute('href', 'https://flags.example.test/flags')
  await edit.click()
  await select.click()
  await dialog.getByRole('option', { name: 'No connection' }).click()
  await dialog.getByRole('button', { name: 'Save link' }).click()
  await expect(dialog).toBeHidden()
  expect(linked).toBeNull()
  await expect(dashboard).toHaveCount(0)
})

test('Docker readiness settings are saved separately from environment placement', async ({ page }) => {
  await mockDashboard(page)
  const environment = { id: 'environment-1', name: 'Production', slug: 'production', branch_pattern: 'main', runtime_engine: 'docker', trigger_mode: 'manual', health_path: '/health', readiness_timeout_seconds: 120, retention_count: 5 }
  let updated
  let smokeUrl
  await page.route('**/api/projects/project-1', (route) => route.fulfill({ json: { id: 'project-1', name: 'Studio', slug: 'studio', repository: { provider: 'github', owner: 'northstar', name: 'studio' } } }))
  await page.route('**/api/projects/project-1/environments', (route) => route.fulfill({ json: { items: [{ ...environment, ...updated }] } }))
  await page.route('**/api/clusters', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/environments/environment-1/readiness', (route) => {
    expect(route.request().method()).toBe('PUT')
    updated = route.request().postDataJSON()
    return route.fulfill({ json: { id: environment.id, ...updated } })
  })

  await page.route('**/api/environments/environment-1/smoke-check', (route) => {
    if (route.request().method() === 'PUT') {
      smokeUrl = route.request().postDataJSON().url
      return route.fulfill({ status: 204 })
    }
    return route.fulfill({ json: { url: smokeUrl ?? null } })
  })

  await page.goto('/projects/project-1/environments')
  await page.getByRole('button', { name: 'Readiness settings' }).click()
  const dialog = page.getByRole('dialog', { name: 'Production readiness settings' })
  await expect(dialog.getByLabel('Health check path')).toHaveValue('/health')
  await dialog.getByLabel('Health check path').fill('/ready')
  await dialog.getByLabel('Readiness timeout (seconds)').fill('45')
  await dialog.getByRole('button', { name: 'Save readiness' }).click()
  await expect(dialog).toHaveCount(0)
  expect(updated).toEqual({ health_path: '/ready', readiness_timeout_seconds: 45 })
  await expect(page.getByText('/ready', { exact: true })).toBeVisible()
  await expect(page.getByText('45s timeout')).toBeVisible()
  await page.getByRole('button', { name: 'Smoke check', exact: true }).click()
  const check = page.getByRole('dialog', { name: 'Post-deploy smoke check' })
  await check.getByLabel('Endpoint URL').fill('https://studio.example.test/ready')
  await check.getByRole('button', { name: 'Save check' }).click()
  await expect(check).toBeHidden()
  expect(smokeUrl).toBe('https://studio.example.test/ready')

})

test('managed cluster placement requires a reviewed namespace grant', async ({ page }) => {
  await mockDashboard(page)
  const clusterId = '018fb3dc-5bb8-7e1e-aeb1-8f4d3aca0010'
  const planId = 'a'.repeat(64)
  let placementPayload
  let grantPayload
  const project = { id: 'project-1', slug: 'studio', name: 'Studio', description: 'Customer application', status: 'active', repository: { provider: 'github', owner: 'northstar', name: 'studio', clone_url: 'https://github.com/northstar/studio.git', default_branch: 'main', private: false }, source_strategy: { kind: 'dockerfile', context: '.', dockerfile: 'Dockerfile', runtime_port: 3000 } }
  const environment = { id: 'environment-1', project_id: 'project-1', project_name: 'Studio', project_slug: 'studio', name: 'Production', slug: 'production', branch_pattern: 'main', trigger_mode: 'push', auto_deploy: false, approval_required: true, preview_policy: 'candidate', health_path: '/health', readiness_timeout_seconds: 120, retention_count: 5, resource_limits: {}, runtime_engine: 'docker', docker_destination_id: null, cluster_id: null, kubernetes_namespace: null }
  await page.route('**/api/projects/project-1', (route) => route.fulfill({ json: project }))
  await page.route('**/api/projects/project-1/environments', (route) => route.fulfill({ json: { items: [environment] } }))
  await page.route('**/api/clusters', (route) => route.fulfill({ json: { items: [{ id: clusterId, name: 'Managed home', provider: 'kubernetes', ownership_class: 'managed', distribution: 'k3s', status: 'connected' }] } }))
  await page.route('**/api/environments/environment-1', async (route) => {
    placementPayload = route.request().postDataJSON()
    await route.fulfill({ json: { id: 'environment-1' } })
  })
  await page.route(`**/api/clusters/${clusterId}/namespace-grants/plan`, async (route) => {
    expect(route.request().postDataJSON()).toEqual({ namespace: 'studio-production' })
    await route.fulfill({ json: { schema_version: 1, mode: 'namespace_grant_plan', mutating: false, cluster_id: clusterId, namespace: 'studio-production', plan_id: planId, manifest_sha256: 'b'.repeat(64), resources: ['Namespace', 'Role', 'RoleBinding'], permissions: ['manage_namespaced_workloads', 'manage_namespaced_secrets'], preserves_existing_namespace: true, already_applied: false } })
  })
  await page.route(`**/api/clusters/${clusterId}/namespace-grants`, async (route) => {
    grantPayload = route.request().postDataJSON()
    await route.fulfill({ status: 201, json: { schema_version: 1, cluster_id: clusterId, namespace: 'studio-production', plan_id: planId, manifest_sha256: 'b'.repeat(64), phase: 'namespace_granted', complete: true, checks: ['namespace_identity', 'deployment_write', 'secret_write', 'storage_claim_write', 'namespace_delete_denied'] } })
  })

  await page.setViewportSize({ width: 320, height: 900 })
  await page.goto('/projects/project-1/environments')
  await page.getByRole('button', { name: 'Configure placement' }).click()
  const dialog = page.getByRole('dialog', { name: 'Configure runtime placement' })
  await dialog.getByRole('button', { name: /Runtime Docker \/ Compose/ }).click()
  await dialog.getByRole('option', { name: /Kubernetes Connected cluster/ }).getByRole('button').click()
  await dialog.getByRole('button', { name: /Kubernetes cluster Choose an option/ }).click()
  await dialog.getByRole('option', { name: /Managed home managed · k3s/ }).getByRole('button').click()
  await expect(dialog.getByRole('button', { name: 'Save placement' })).toBeDisabled()
  await expect(dialog.getByRole('heading', { name: 'Scoped namespace access' })).toBeVisible()
  await dialog.getByRole('button', { name: 'Review namespace grant' }).click()
  await expect(dialog.getByText('RoleBinding', { exact: true })).toBeVisible()
  const confirmation = `grant:${clusterId}:studio-production:${planId}`
  await dialog.getByLabel('Type the exact grant confirmation').fill(confirmation)
  await dialog.getByRole('button', { name: 'Apply scoped access' }).click()
  await expect(dialog.getByText('Namespace access verified and recorded.')).toBeVisible()
  expect(grantPayload).toEqual({ namespace: 'studio-production', plan_id: planId, confirmation })
  await expect(dialog.getByRole('button', { name: 'Save placement' })).toBeEnabled()
  await expect.poll(() => page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth)).toBe(true)
  await dialog.getByRole('button', { name: 'Save placement' }).click()
  await expect.poll(() => placementPayload).toMatchObject({ runtime_engine: 'kubernetes', cluster_id: clusterId, kubernetes_namespace: 'studio-production' })
})

test('a project X-ray traces source ownership to the public route', async ({ page }) => {
  await mockDashboard(page)
  const now = new Date().toISOString()
  await page.route('**/api/projects/project-1/xray', (route) => route.fulfill({ json: {
    observed_at: now,
    summary: { health: 'healthy', healthy_resources: 7, attention_resources: 0, environments: 1, active_deployments: 1, services: 1, routes: 1, secret_bindings: 0, kubernetes_applications: 1 },
    nodes: [
      { id: 'repository:one', kind: 'Repository', name: 'northstar/studio', status: 'healthy', lane: 'source', detail: 'github · main', owner: 'Project source', metadata: { private: true } },
      { id: 'project:project-1', kind: 'Project', name: 'Studio', status: 'active', lane: 'source', detail: 'compose source strategy', owner: 'DEEPLOi control plane', metadata: { slug: 'studio' } },
      { id: 'environment:one', kind: 'Environment', name: 'Production', status: 'configured', lane: 'delivery', detail: 'main → This DEEPLOi host', owner: 'Project release policy', metadata: { approval_required: true } },
      { id: 'kubernetes-application:one', kind: 'Kubernetes application', name: 'studio', status: 'ready', lane: 'runtime', detail: 'Edge k3s / studio-prod', owner: 'DEEPLOi server-side apply', metadata: { drift: 'clear', desired_resources: 8 }, href: '/projects/project-1#kubernetes-runtime' },
      { id: 'deployment:one', kind: 'Deployment', name: 'studio-production', status: 'active', lane: 'runtime', detail: 'compose · This DEEPLOi host', owner: 'DEEPLOi managed runtime', metadata: { active: true }, href: '/deployments?focus=one' },
      { id: 'service:one', kind: 'Service', name: 'web', status: 'healthy', lane: 'runtime', detail: '192.0.2.10:22010 → :3000', owner: 'Deployment service', metadata: { container_id: 'studio-web-1' }, href: '/projects/project-1/logs' },
      { id: 'route:one', kind: 'Route', name: 'studio.example.test/', status: 'active', lane: 'edge', detail: 'managed TLS · public access', owner: 'Traffic edge', metadata: { domain: 'studio.example.test' }, href: '/projects/project-1/routes' },
    ],
    edges: [
      { id: 'repo-project', source: 'repository:one', target: 'project:project-1', relationship: 'sources' },
      { id: 'project-env', source: 'project:project-1', target: 'environment:one', relationship: 'owns' },
      { id: 'env-kubernetes', source: 'environment:one', target: 'kubernetes-application:one', relationship: 'runs as' },
      { id: 'env-deployment', source: 'environment:one', target: 'deployment:one', relationship: 'deploys' },
      { id: 'deployment-service', source: 'deployment:one', target: 'service:one', relationship: 'runs' },
      { id: 'service-route', source: 'service:one', target: 'route:one', relationship: 'routes traffic' },
    ],
    issues: [],
    timeline: [{ id: 'event:one', kind: 'release', status: 'active', message: 'Traffic switched after readiness verification', resource_id: 'deployment:one', created_at: now }],
  } }))
  await page.route('**/api/projects/project-1/kubernetes', (route) => route.fulfill({ json: {
    observed_at: now,
    items: [{
      available: true,
      environment: { id: 'environment-1', name: 'Production' },
      cluster: { id: 'cluster-1', name: 'Edge k3s', status: 'connected', distribution: 'k3s' },
      namespace: 'studio-prod',
      application: { id: 'app-1', name: 'studio', status: 'ready', manifest_hash: 'cafe1234', drift_state: { status: 'clear' } },
      runtime: {
        observed_at: now,
        node_pool: { total: 3, ready: 3 },
        workloads: [{ kind: 'Deployment', name: 'studio-worker', namespace: 'studio-prod', ready: 1, desired: 2, status: 'warning' }],
        nodes: [{ name: 'edge-1', ready: true, pods: 7 }, { name: 'edge-2', ready: true, pods: 6 }],
        pods: [
          { name: 'studio-worker-a1', namespace: 'studio-prod', node: 'edge-1', phase: 'Running', ready: true, workload_kind: 'Deployment', workload: 'studio-worker' },
          { name: 'studio-worker-b2', namespace: 'studio-prod', node: 'edge-2', phase: 'Running', ready: false, workload_kind: 'Deployment', workload: 'studio-worker' },
        ],
        issues: [{ severity: 'warning', title: 'Worker is below target', resource: 'studio-worker', detail: '1 of 2 instances are ready.' }],
      },
    }],
  } }))
  await page.route('**/api/clusters/cluster-1/pods/studio-prod/studio-worker-a1/logs?tail=500', (route) => route.fulfill({ json: { cluster_id: 'cluster-1', cluster_name: 'Edge k3s', namespace: 'studio-prod', pod: 'studio-worker-a1', node: 'edge-1', phase: 'Running', containers: ['worker'], items: [{ source: 'studio-worker-a1', engine: 'kubernetes', available: true, logs: '2026-11-24T18:40:00.000Z INFO project pod ready' }], truncated: false } }))
  await page.route('**/api/clusters/cluster-1/pods/studio-prod/studio-worker-a1/logs/events**', (route) => route.fulfill({ status: 200, contentType: 'text/event-stream', body: '' }))
  await page.route('**/api/projects/project-1', (route) => route.fulfill({ json: { id: 'project-1', name: 'Studio', slug: 'studio', status: 'active', source_strategy_version: 1, repository: { provider: 'github', owner: 'northstar', name: 'studio', default_branch: 'main', private: true }, source_strategy: { kind: 'compose' } } }))

  await page.goto('/projects/project-1')
  await expect(page.getByRole('heading', { name: 'One application, every moving part.' })).toBeVisible()
  await expect(page.getByRole('button', { name: /Service web, healthy/ })).toBeVisible()
  await page.getByRole('button', { name: /Service web, healthy/ }).click()
  await expect(page.getByRole('complementary', { name: 'web details' })).toContainText('studio-web-1')
  await expect(page.getByRole('link', { name: 'Open service workspace' })).toHaveAttribute('href', '/projects/project-1/logs')
  await page.getByRole('button', { name: 'List' }).click()
  await expect(page.getByRole('columnheader', { name: 'Observed detail' })).toBeVisible()
  await expect(page.getByText('studio.example.test/', { exact: true })).toBeVisible()
  await expect(page.getByRole('heading', { name: 'Project Kubernetes' })).toBeVisible()
  await expect(page.getByText('studio-prod', { exact: true }).first()).toBeVisible()
  await expect(page.getByText('edge-2', { exact: true }).first()).toBeVisible()
  await expect(page.getByText('Worker is below target')).toBeVisible()
  await page.getByRole('button', { name: 'Inspect logs' }).first().click()
  const podPanel = page.getByRole('region', { name: 'Terminal panel' })
  await expect(page.getByRole('dialog')).toHaveCount(0)
  await expect(podPanel).toContainText('Deployment / studio-worker')
  await expect(podPanel.getByRole('log')).toContainText('project pod ready')
  await expect(podPanel).toContainText('external values may still appear')
  await podPanel.getByRole('button', { name: 'Collapse terminal panel' }).click()
  await expect(page.getByRole('button', { name: 'Inspect logs' }).first()).toBeFocused()
  await page.setViewportSize({ width: 320, height: 800 })
  await page.reload()
  await expect(page.getByRole('heading', { name: 'Project Kubernetes' })).toBeVisible()
  await expect.poll(() => page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true)
})

test('a source can save a Docker variable on an exact branch scope', async ({ page }) => {
  await mockDashboard(page)
  let saved
  await page.route('**/api/projects/project-1', (route) => route.fulfill({ json: { id: 'project-1', name: 'Studio', slug: 'studio', repository: { provider: 'github', owner: 'northstar', name: 'studio' } } }))
  await page.route('**/api/projects/project-1/environments', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/variable-scopes/project/project-1', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/variable-scopes/project/project-1?branch=feature%2Fapi', (route) => route.fulfill({ json: { items: saved ? [{ runtime_name: 'API_URL', use_at_build: false }] : [] } }))
  await page.route('**/api/variable-scopes/project/project-1/API_URL?branch=feature%2Fapi', (route) => {
    expect(route.request().method()).toBe('PUT')
    saved = route.request().postDataJSON()
    return route.fulfill({ status: 204 })
  })
  await page.goto('/projects/project-1/secrets')
  await page.getByRole('button', { name: 'Source and branch variables' }).click()
  await page.getByLabel('Variable branch').fill('feature/api')
  await page.getByRole('button', { name: 'Open variable scope' }).click()
  await expect(page.getByRole('heading', { name: 'Branch feature/api' })).toBeVisible()
  await expect(page.getByRole('heading', { name: 'Saved variables' })).toBeVisible()
  await expect(page.getByRole('heading', { name: 'Add or edit a variable' })).toBeVisible()
  await page.getByLabel('Scoped variable name').fill('API_URL')
  await page.getByLabel('Scoped variable value').fill('fixture-only')
  await page.getByRole('button', { name: 'Save scoped variable' }).click()
  await expect(page.getByText('Variable saved.')).toBeVisible()
  await expect(page.getByLabel('Scoped variable value')).toHaveValue('')
  expect(saved).toEqual({ value: 'fixture-only', use_at_build: false })
})

test('a project exposes a primary repository action and a structured variables editor', async ({ page }) => {
  await mockDashboard(page)
  await page.route('**/api/projects', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/project-groups/group-1', (route) => route.fulfill({ json: {
    project: { id: 'group-1', name: 'Studio' }, sources: [], environments: [], recent_releases: [],
  } }))
  await page.route('**/api/variable-scopes/project-group/group-1', (route) => route.fulfill({ json: { items: [] } }))
  await page.goto('/projects/groups/group-1')
  const repository = page.getByRole('link', { name: 'Add repository' })
  const settings = page.getByRole('button', { name: 'Project settings' })
  await expect(repository).toHaveAttribute('href', '/projects/import?group=group-1')
  const background = (element) => getComputedStyle(element).backgroundColor
  expect(await repository.evaluate(background)).not.toBe(await settings.evaluate(background))
  await page.getByRole('button', { name: 'Use light theme' }).click()
  expect(await repository.evaluate(background)).not.toBe(await settings.evaluate(background))
  await page.getByRole('button', { name: 'Project variables' }).click()
  await expect(page.getByRole('group', { name: 'Variable scope' })).toBeVisible()
  await expect(page.getByRole('region', { name: 'Saved variables' })).toBeVisible()
  await expect(page.getByRole('heading', { name: 'Add or edit a variable' })).toBeVisible()
})

test('a Docker project imports .env into the selected branch scope', async ({ page }) => {
  await mockDashboard(page)
  let imported = false
  await page.route('**/api/project-groups/group-1', (route) => route.fulfill({ json: { project: { id: 'group-1', name: 'Studio' }, sources: [], environments: [], recent_releases: [] } }))
  await page.route('**/api/variable-scopes/project-group/group-1', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/variable-scopes/project-group/group-1?branch=feature%2Fapi', (route) => {
    if (route.request().method() === 'GET') return route.fulfill({ json: { items: [
      { runtime_name: 'BUILD_TOKEN', use_at_build: true },
      ...(imported ? [{ runtime_name: 'MODE', use_at_build: false }] : []),
    ] } })
    expect(route.request().method()).toBe('PUT')
    expect(route.request().postDataJSON()).toEqual({ items: [
      { name: 'BUILD_TOKEN', value: 'test-replacement' }, { name: 'MODE', value: 'strict' },
    ] })
    imported = true
    return route.fulfill({ json: { count: 2 } })
  })

  await page.goto('/projects/groups/group-1')
  await page.getByRole('button', { name: 'Project variables' }).click()
  await page.getByLabel('Variable branch').fill('feature/api')
  await page.getByRole('button', { name: 'Open variable scope' }).click()
  await page.getByRole('button', { name: 'Import .env' }).click()
  const dialog = page.getByRole('dialog', { name: 'Import .env into branch feature/api' })
  await dialog.getByLabel('.env contents').fill('BUILD_TOKEN=test-replacement\nMODE="strict"')
  await expect(dialog.getByText('1 new, 1 to replace')).toBeVisible()
  await expect(dialog.getByRole('list', { name: 'Variable names to import' })).toHaveText('BUILD_TOKENMODE')
  await dialog.getByRole('button', { name: 'Import variables' }).click()
  await expect(dialog).toBeHidden()
  await expect(page.getByText('Imported 2 variables.')).toBeVisible()
  await expect(page.getByRole('button', { name: 'Replace MODE' })).toBeVisible()
  await expect(page.getByText('BuildKit secret', { exact: true })).toBeVisible()
})

test('a source configures signed branch previews and requests cleanup', async ({ page }) => {
  await mockDashboard(page)
  let settings = null
  let closing = false
  await page.route('**/api/projects/project-1', (route) => route.fulfill({ json: {
    id: 'project-1', name: 'Studio', slug: 'studio', repository: { provider: 'github', owner: 'northstar', name: 'studio' },
    source_strategy: { kind: 'dockerfile', runtime_port: 8080 },
  } }))
  await page.route('**/api/projects/project-1/environments', (route) => route.fulfill({ json: { items: [
    { id: 'docker-env', name: 'Development', branch_pattern: 'dev', runtime_engine: 'docker' },
  ] } }))
  await page.route('**/api/docker-destinations', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/clusters', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/projects/project-1/branch-previews', (route) => {
    if (route.request().method() === 'PUT') {
      settings = route.request().postDataJSON()
      return route.fulfill({ status: 204 })
    }
    return route.fulfill({ json: { settings, limit: 5, items: settings ? [{
      id: 'preview-id', branch: 'preview/card', release_status: 'active', expires_at: 1893456000, expiring: closing,
      cleanup_status: closing ? 'queued' : null, host_address: '127.0.0.1', host_port: 22001,
      release_id: 'preview-release',
    }] : [] } })
  })
  await page.route('**/api/projects/project-1/branch-previews/preview-id', (route) => {
    expect(route.request().method()).toBe('DELETE')
    closing = true
    return route.fulfill({ status: 202, json: {} })
  })
  await page.setViewportSize({ width: 320, height: 800 })
  await page.goto('/projects/project-1/environments')
  await page.getByText('Branch previews', { exact: true }).click()
  await page.getByRole('button', { name: 'Configure previews' }).click()
  const config = page.getByRole('dialog', { name: 'Configure branch previews' })
  await config.getByLabel('Enable automatic previews').check()
  await config.getByLabel('Lifetime (hours)').fill('6')
  await config.getByRole('button', { name: 'Save preview settings' }).click()
  await expect(config).toBeHidden()
  expect(settings).toEqual({ enabled: true, template_id: 'docker-env', branch_prefix: 'preview/', ttl_hours: 6 })
  const previews = page.getByRole('list', { name: 'Branch preview environments' })
  await expect(previews.getByRole('link', { name: 'Open preview' })).toHaveAttribute('href', 'http://127.0.0.1:22001')
  await previews.getByRole('button', { name: 'Expire preview' }).click()
  const confirm = page.getByRole('dialog', { name: 'Clean up branch preview' })
  await confirm.getByRole('button', { name: 'Schedule cleanup' }).click()
  await expect(previews.getByText('Expiring')).toBeVisible()
  await expect(previews.getByRole('link', { name: 'Open preview' })).toHaveCount(0)
})

test('a ready HTTPS preview shares its link until expiry', async ({ page }) => {
  await mockDashboard(page)
  await page.route('**/api/projects/project-1', (route) => route.fulfill({ json: {
    id: 'project-1', name: 'Studio', slug: 'studio', repository: { provider: 'github', owner: 'northstar', name: 'studio' },
  } }))
  await page.route('**/api/projects/project-1/environments', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/clusters', (route) => route.fulfill({ json: { items: [] } }))
  const sha = 'a'.repeat(40)
  const url = 'https://deplj-pr-test.preview.example.test'
  let expiring = false
  await page.route('**/api/projects/project-1/branch-previews', (route) => route.fulfill({ json: {
    items: [{ id: 'preview-id', branch: 'preview/card', pull_request_number: 14, expiring,
      expires_at: 1893456000, preview_sha: sha, application_sha: sha, application_status: 'ready',
      preview_url: url }],
  } }))
  await page.goto('/projects/project-1/environments')
  await page.getByText('Branch previews', { exact: true }).click()
  const link = page.getByRole('link', { name: 'Open HTTPS preview' })
  await expect(link).toHaveAttribute('href', url)
  expiring = true
  await page.reload()
  const details = page.locator('details').filter({ has: page.getByText('Branch previews', { exact: true }) })
  if ((await details.getAttribute('open')) === null) await page.getByText('Branch previews', { exact: true }).click()
  await expect(page.getByText('Expiring', { exact: true })).toBeVisible()
  await expect(link).toHaveCount(0)
})

test('a running Kubernetes preview can retry its latest failed commit review', async ({ page }) => {
  await mockDashboard(page)
  await page.route('**/api/projects/project-1', (route) => route.fulfill({ json: {
    id: 'project-1', name: 'Studio', slug: 'studio', repository: { provider: 'github', owner: 'northstar', name: 'studio' },
  } }))
  await page.route('**/api/projects/project-1/environments', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/clusters', (route) => route.fulfill({ json: { items: [] } }))
  const sha = 'a'.repeat(40)
  const deployed = 'b'.repeat(40)
  let retried = false
  await page.route('**/api/projects/project-1/branch-previews/preview-id/reviews/failed-job/retry', (route) => {
    expect(route.request().method()).toBe('POST')
    retried = true
    return route.fulfill({ status: 202 })
  })
  await page.route('**/api/projects/project-1/branch-previews', (route) => route.fulfill({ json: {
    items: [{
      id: 'preview-id', branch: 'preview/card', pull_request_number: 14, expires_at: 1893456000,
      preview_sha: sha, application_sha: deployed, application_status: 'ready',
      review_job_id: retried ? 'next-job' : 'failed-job', review_status: retried ? 'queued' : 'failed', review_error: 'Add a regular deplj.yaml file at the repository root',
    }],
  } }))
  await page.goto('/projects/project-1/environments')
  await page.getByText('Branch previews', { exact: true }).click()
  const preview = page.getByRole('listitem').filter({ hasText: 'PR #14' })
  await expect(preview.getByText('Commit review')).toBeVisible()
  await expect(preview.locator(`code[title="${sha}"]`)).toBeVisible()
  await expect(preview.getByText('Failed', { exact: true })).toBeVisible()
  await expect(preview.getByText('Add a regular deplj.yaml file at the repository root')).toBeVisible()
  await expect(preview.getByText('Deployment', { exact: true })).toBeVisible()
  await expect(preview.locator(`code[title="${deployed}"]`)).toBeVisible()
  await expect(preview.getByText('Ready', { exact: true })).toBeVisible()
  await preview.getByRole('button', { name: 'Retry review' }).click()
  await expect(preview.getByText('Queued', { exact: true })).toBeVisible()
  await expect(preview.getByRole('button', { name: 'Retry review' })).toHaveCount(0)
  await expect(preview.locator(`code[title="${sha}"]`)).toBeVisible()
  await expect(preview.locator(`code[title="${deployed}"]`)).toBeVisible()
})

for (const requiresApproval of [false, true]) {
  test(`a failed Kubernetes preview deployment can be retried ${requiresApproval ? 'with approval' : 'directly'}`, async ({ page }) => {
    await mockDashboard(page)
    await page.route('**/api/projects/project-1', (route) => route.fulfill({ json: {
      id: 'project-1', name: 'Studio', slug: 'studio', repository: { provider: 'github', owner: 'northstar', name: 'studio' },
    } }))
    await page.route('**/api/projects/project-1/environments', (route) => route.fulfill({ json: { items: [] } }))
    await page.route('**/api/clusters', (route) => route.fulfill({ json: { items: [] } }))
    const sha = 'a'.repeat(40)
    let queued = false
    await page.route('**/api/projects/project-1/branch-previews/preview-id/deployments/failed-apply/retry', (route) => {
      expect(route.request().method()).toBe('POST')
      queued = !requiresApproval
      return route.fulfill({ status: 202, json: requiresApproval
        ? { status: 'awaiting_approval', group_id: 'studio-group' }
        : { status: 'queued', job_id: 'next-apply' } })
    })
    await page.route('**/api/projects/project-1/branch-previews', (route) => route.fulfill({ json: {
      items: [{
        id: 'preview-id', branch: 'preview/card', pull_request_number: 14, expires_at: 1893456000,
        preview_sha: sha, application_sha: sha, review_status: 'succeeded',
        application_status: queued ? 'queued' : 'failed', failed_application_job_id: queued ? null : 'failed-apply',
        application_error: queued ? null : 'The deployment did not become ready.',
      }],
    } }))
    await page.goto('/projects/project-1/environments')
    await page.getByText('Branch previews', { exact: true }).click()
    const preview = page.getByRole('listitem').filter({ hasText: 'PR #14' })
    await expect(preview.getByText('The deployment did not become ready.')).toBeVisible()
    await preview.getByRole('button', { name: 'Retry deployment' }).click()
    await expect(preview.getByRole('button', { name: 'Retry deployment' })).toHaveCount(0)
    if (requiresApproval) {
      await expect(preview.getByRole('link', { name: 'Open project approvals' }))
        .toHaveAttribute('href', '/projects/groups/studio-group#kubernetes-approvals')
    } else {
      await expect(preview.getByText('Queued', { exact: true })).toBeVisible()
      await expect(preview.getByText('The deployment did not become ready.')).toHaveCount(0)
    }
    await expect(preview.locator(`code[title="${sha}"]`)).toHaveCount(2)
  })
}

test('a Docker environment can preview and import multiple variable names', async ({ page }) => {
  await mockDashboard(page)
  await page.route('**/api/projects/project-1', (route) => route.fulfill({ json: { id: 'project-1', name: 'Studio', slug: 'studio', repository: { provider: 'github', owner: 'northstar', name: 'studio' } } }))
  await page.route('**/api/projects/project-1/environments', (route) => route.fulfill({ json: { items: [{ id: 'production', name: 'Production', runtime_engine: 'docker' }] } }))
  await page.route('**/api/environments/production/secrets', (route) => route.fulfill({ json: { items: [{ runtime_name: 'API_URL', use_at_build: false }] } }))
  await page.route('**/api/environments/production/variables', (route) => {
    expect(route.request().method()).toBe('PUT')
    expect(route.request().postDataJSON()).toEqual({ items: [{ name: 'API_URL', value: 'https://example.test' }, { name: 'MODE', value: 'strict' }] })
    return route.fulfill({ json: { count: 2 } })
  })

  await page.goto('/projects/project-1/secrets?environment=production')
  await page.getByRole('button', { name: 'Import .env' }).click()
  const dialog = page.getByRole('dialog', { name: 'Import .env into Production' })
  await dialog.getByLabel('.env contents').fill('API_URL=first\nAPI_URL=second')
  await expect(dialog.getByRole('button', { name: 'Import variables' })).toBeDisabled()
  await dialog.getByLabel('.env contents').fill('API_URL=https://example.test\nMODE="strict"')
  await expect(dialog.getByText('1 new, 1 to replace')).toBeVisible()
  await expect(dialog.getByRole('list', { name: 'Variable names to import' })).toHaveText('API_URLMODE')
  await dialog.getByRole('button', { name: 'Import variables' }).click()
  await expect(page.getByText('2 variables imported for Production.')).toBeVisible()
})

test('a Docker release reviews the selected environment before queueing', async ({ page }) => {
  await mockDashboard(page)
  const project = { id: 'project-1', name: 'Studio', slug: 'studio', status: 'active', repository: { provider: 'github', owner: 'northstar', name: 'studio' }, source_strategy: { kind: 'dockerfile' } }
  const commit = 'a'.repeat(40)
  let queued
  await page.route('**/api/projects/project-1', (route) => route.fulfill({ json: project }))
  await page.route('**/api/projects/project-1/environments', (route) => route.fulfill({ json: { items: [
    { id: 'dev-env', name: 'Development', auto_deploy: true },
    { id: 'prod-env', name: 'Production', approval_required: true, docker_destination_name: 'Edge Docker', health_path: '/ready', readiness_timeout_seconds: 45 },
  ] } }))
  await page.route('**/api/environments/dev-env/effective-variables', (route) => route.fulfill({ json: { items: [{ runtime_name: 'DEV_ONLY' }] } }))
  await page.route('**/api/environments/prod-env/effective-variables', (route) => route.fulfill({ json: { items: [{ runtime_name: 'API_TOKEN', use_at_build: false, origin: 'project_branch' }, { runtime_name: 'BUILD_TOKEN', use_at_build: true }] } }))
  await page.route('**/api/projects/project-1/releases', (route) => {
    if (route.request().method() === 'GET') return route.fulfill({ json: { items: [] } })
    queued = route.request().postDataJSON()
    return route.fulfill({ status: 202, json: { id: 'release-1' } })
  })
  await page.route('**/api/releases/release-1', (route) => route.fulfill({ json: {
    release: { id: 'release-1', commit_sha: commit, status: 'queued', trigger_kind: 'manual', environment_name: 'Production' }, events: [], jobs: [], job_events: [],
  } }))

  await page.goto('/projects/project-1/releases')
  await page.getByRole('button', { name: 'Queue release' }).click()
  const dialog = page.getByRole('dialog', { name: 'Queue an immutable release' })
  await expect(dialog.getByText('DEV_ONLY')).toBeVisible()
  await dialog.getByRole('radio', { name: 'Production' }).check()
  await expect(dialog.getByText('Edge Docker')).toBeVisible()
  await expect(dialog.getByText('/ready (45s timeout)')).toBeVisible()
  await expect(dialog.getByText('API_TOKEN')).toBeVisible()
  await expect(dialog.getByText(/Runtime \/ Source branch/)).toBeVisible()
  await expect(dialog.getByText('BUILD_TOKEN')).toBeVisible()
  await expect(dialog.getByText('DEV_ONLY')).toHaveCount(0)
  await expect(dialog.getByRole('button', { name: 'Queue release' })).toBeDisabled()
  await dialog.getByRole('textbox', { name: 'Full commit SHA' }).fill(commit)
  await dialog.getByRole('button', { name: 'Queue release' }).click()
  await expect(page).toHaveURL(/\/projects\/project-1\/releases\/release-1$/)
  expect(queued).toMatchObject({ environment_id: 'prod-env', commit_sha: commit })
})

test('an active OCI release can be reviewed and staged in another environment', async ({ page }) => {
  await mockDashboard(page)
  const sha = 'a'.repeat(64)
  const project = { id: 'project-1', name: 'Studio', slug: 'studio', status: 'active', repository: { provider: 'registry', owner: 'example', name: 'app' }, source_strategy: { kind: 'image' } }
  await page.route('**/api/projects/project-1', (route) => route.fulfill({ json: project }))
  await page.route('**/api/projects/project-1/environments', (route) => route.fulfill({ json: { items: [
    { id: 'stage', name: 'Staging', runtime_engine: 'docker' },
    { id: 'prod', name: 'Production', runtime_engine: 'docker' },
  ] } }))
  for (const id of ['source-release', 'target-release']) {
    await page.route(`**/api/releases/${id}`, (route) => route.fulfill({ json: {
      release: { id, commit_sha: sha, status: id === 'source-release' ? 'active' : 'queued',
        actor: 'owner', trigger_kind: 'manual', image_source: true, environment_id: 'stage', environment_name: 'Staging' },
      events: [], jobs: [], job_events: [],
    } }))
  }
  await page.route('**/api/releases/source-release/environment-promotion**', async (route) => {
    if (route.request().method() === 'POST') {
      expect(route.request().postDataJSON()).toEqual({ environment_id: 'prod', confirmation: 'reviewed' })
      return route.fulfill({ status: 202, json: { id: 'target-release' } })
    }
    return route.fulfill({ json: { confirmation: 'reviewed', review: {
      source_environment: 'Staging', target_environment: 'Production', target_destination: 'Edge Docker',
      runtime_port: 8080, image: `example/app@sha256:${sha}`, source_smoke_check: { status: 'passed', http_status: 200 },
      variables: { PRODUCTION_TOKEN: { change: 'added', origin: 'environment' } }, routes: [['prod.example.test', '/', 'existing']],
    } } })
  })
  await page.goto('/projects/project-1/releases/source-release')
  await page.getByRole('button', { name: 'Promote to environment' }).click()
  const dialog = page.getByRole('dialog', { name: 'Promote image to another environment' })
  await dialog.getByRole('button', { name: /Target environment/ }).click()
  await dialog.getByRole('option', { name: 'Production' }).getByRole('button').click()
  await expect(dialog.getByText('PRODUCTION_TOKEN')).toBeVisible()
  await expect(dialog.getByText('Source smoke check: passed (HTTP 200)')).toBeVisible()
  await dialog.getByRole('button', { name: 'Queue target candidate' }).click()
  await expect(page).toHaveURL(/\/releases\/target-release$/)
})

test('a failed release exposes its stage, diagnosis, and syntax-aware build log', async ({ page }) => {
  await mockDashboard(page)
  const project = { id: 'project-1', name: 'Studio', slug: 'studio', status: 'active', source_strategy_version: 1, repository: { provider: 'github', owner: 'northstar', name: 'studio', default_branch: 'main', private: true }, source_strategy: { kind: 'dockerfile' } }
  await page.route('**/api/projects/project-1', (route) => route.fulfill({ json: project }))
  await page.route('**/api/releases/release-1', (route) => route.fulfill({ json: {
    release: { id: 'release-1', commit_sha: 'd34db33fd34db33fd34db33fd34db33fd34db33f', ref_name: 'main', actor: 'owner', trigger_kind: 'manual', status: 'failed', error_category: 'build_failed', error_message: 'npm exited with status 1', environment_name: 'Production', created_at: '2026-11-24T10:00:00Z', started_at: '2026-11-24T10:00:00Z', finished_at: '2026-11-24T10:00:13Z' },
    events: [
      { id: 1, to_status: 'queued', message: 'Release queued', created_at: '2026-11-24T10:00:00Z' },
      { id: 2, to_status: 'fetching', message: 'Fetching immutable source', created_at: '2026-11-24T10:00:01Z' },
      { id: 3, to_status: 'validating', message: 'Validating source configuration', created_at: '2026-11-24T10:00:03Z' },
      { id: 4, to_status: 'building', message: 'Building container image', created_at: '2026-11-24T10:00:04Z' },
      { id: 5, to_status: 'failed', message: 'Build command failed', created_at: '2026-11-24T10:00:13Z' },
    ],
    jobs: [{ id: 'job-1', job_type: 'release.pipeline', status: 'failed', attempts: 1, max_attempts: 3 }],
    job_events: [
      { id: 1, stage: 'source', level: 'info', event_type: 'started', message: 'git checkout d34db33f', metadata: { program: 'git', stream: 'stdout' }, created_at: '2026-11-24T10:00:01Z' },
      { id: 2, stage: 'build', level: 'info', event_type: 'process_output', message: 'npm run build', metadata: { program: 'npm', stream: 'stdout' }, created_at: '2026-11-24T10:00:04Z' },
      { id: 3, stage: 'build', level: 'error', event_type: 'process_output', message: 'npm ERR! TypeScript compilation failed\nexited with status 1', metadata: { program: 'npm', stream: 'stderr' }, created_at: '2026-11-24T10:00:12Z' },
    ],
    pipeline: { status: 'failed', active_stage: 'build', stages: [
      { id: 'source', label: 'Source', state: 'succeeded', duration_ms: 2000, attempt: 1, max_attempts: 3 },
      { id: 'validate', label: 'Validate', state: 'succeeded', duration_ms: 1000, attempt: 1, max_attempts: 3 },
      { id: 'build', label: 'Build', state: 'failed', duration_ms: 9000, attempt: 1, max_attempts: 3, failure: { category: 'build_failed', message: 'npm exited with status 1' }, next_action: 'Correct this stage failure, then create a release for the corrected immutable revision.' },
      { id: 'stage', label: 'Stage', state: 'skipped', duration_ms: null, attempt: 1, max_attempts: 3 },
      { id: 'verify', label: 'Verify', state: 'skipped', duration_ms: null, attempt: 1, max_attempts: 3 },
      { id: 'promote', label: 'Promote', state: 'skipped', duration_ms: null, attempt: 1, max_attempts: 3 },
    ] },
  } }))

  await page.goto('/projects/project-1/releases/release-1')
  await expect(page.getByRole('heading', { name: 'Step timeline' })).toBeVisible()
  await expect(page.getByRole('button', { name: /Build, failed, 9s/ })).toBeVisible()
  await expect(page.getByRole('heading', { name: 'Build Failed' })).toBeVisible()
  await expect(page.getByText('1 of 3')).toBeVisible()
  await page.getByRole('button', { name: /Build, failed, 9s/ }).focus()
  await page.keyboard.press('Enter')
  const terminal = page.getByRole('region', { name: 'release.d34db33f.build live terminal' })
  await expect(terminal.getByRole('status')).toContainText('polling')
  await expect(terminal.getByRole('log')).toContainText('npm ERR! TypeScript compilation failed')
  await expect(terminal.getByRole('button', { name: 'Copy' })).toBeVisible()
  await expect(terminal.getByRole('button', { name: 'Save' })).toBeVisible()
  await terminal.getByRole('button', { name: 'Dock terminal' }).click()
  const panel = page.getByRole('region', { name: 'Terminal panel' })
  await expect(panel.getByRole('log')).toContainText('npm ERR! TypeScript compilation failed')
  await page.setViewportSize({ width: 320, height: 800 })
  await expect(panel.getByRole('button', { name: 'Collapse terminal panel' })).toBeInViewport()
  await page.reload()
  await expect(page.getByRole('heading', { name: 'Step timeline' })).toBeVisible()
  await expect.poll(() => page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true)
})

test('destinations keep direct Docker placement first-class', async ({ page }) => {
  await mockDashboard(page)
  await page.route('**/api/diagnostics', (route) => route.fulfill({ json: { ready: true, dependencies: [{ name: 'docker', available: true, version: 'Docker 29.1.1' }], host_address: '192.0.2.10', port_range: { start: 22000, end: 22999 } } }))
  await page.route('**/api/deployments', (route) => route.fulfill({ json: { items: [{ id: 'deployment-1', project_name: 'Studio', status: 'active', active: true, service_count: 2 }] } }))
  await page.route('**/api/clusters', (route) => route.fulfill({ json: { items: [{ id: 'cluster-1', name: 'Edge k3s', provider: 'k3s', server_url: 'https://192.0.2.20:6443', status: 'connected', node_count: 3, last_checked_at: new Date().toISOString() }] } }))

  await page.goto('/destinations')
  await expect(page.getByRole('heading', { name: 'Deployment destinations' })).toBeVisible()
  await expect(page.getByRole('heading', { name: 'This DEEPLOi host', level: 2 })).toBeVisible()
  await expect(page.getByText('Docker 29.1.1')).toBeVisible()
  await expect(page.getByText('Edge k3s')).toBeVisible()
  await expect(page.getByRole('heading', { name: 'Docker capacity' })).toBeVisible()
  await expect(page.getByText('18.6%')).toBeVisible()
})

test('a Docker context can be connected as a standalone server destination', async ({ page }) => {
  await mockDashboard(page)
  let created = false
  await page.unroute('**/api/docker-destinations')
  await page.route('**/api/docker-destinations', async (route) => {
    if (route.request().method() === 'POST') {
      const body = route.request().postDataJSON()
      expect(body.context_name).toBe('deplj-edge')
      created = true
      return route.fulfill({ status: 201, json: { id: 'server-1', status: 'connected', docker_version: '29.8.0' } })
    }
    return route.fulfill({ json: { items: created ? [{ id: 'server-1', name: 'Edge server', context_name: 'deplj-edge', advertised_address: '192.168.1.20', bind_address: '0.0.0.0', status: 'connected', docker_version: '29.8.0', last_checked_at: new Date().toISOString() }] : [] } })
  })
  await page.route('**/api/diagnostics', (route) => route.fulfill({ json: { ready: true, dependencies: [{ name: 'docker', available: true, version: 'Docker 29.8.0' }], host_address: '192.0.2.10', port_range: { start: 22000, end: 22999 } } }))
  await page.route('**/api/deployments', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/clusters', (route) => route.fulfill({ json: { items: [] } }))

  await page.goto('/destinations')
  await page.getByRole('button', { name: 'Connect server' }).first().click()
  const dialog = page.getByRole('dialog', { name: 'Connect a Docker server' })
  await expect(dialog).toContainText('docker context create')
  const save = dialog.getByRole('button', { name: 'Save and test' })
  const bindAddress = dialog.getByRole('textbox', { name: 'Container bind address' })
  for (const viewport of [{ width: 1000, height: 850 }, { width: 320, height: 480 }]) {
    await page.setViewportSize(viewport)
    await expect(save).toBeInViewport({ ratio: 1 })
    await bindAddress.scrollIntoViewIfNeeded()
    await expect(bindAddress).toBeInViewport({ ratio: 1 })
    await expectDialogToFit(dialog)
  }
  await save.click()
  await expect(page.getByText('Edge server', { exact: true })).toBeVisible()
  await expect(page.getByText('29.8.0', { exact: true })).toBeVisible()
})

test('demo destinations disclose simulated Docker without reporting a false outage', async ({ page }) => {
  await mockDashboard(page, true, true)
  await page.route('**/api/diagnostics', (route) => route.fulfill({ json: { ready: false, dependencies: [{ name: 'docker', available: false, detail: 'socket unavailable' }], host_address: '127.0.0.1', port_range: { start: 23000, end: 23999 } } }))
  await page.route('**/api/deployments', (route) => route.fulfill({ json: { items: [{ id: 'deployment-1', project_name: 'Studio', status: 'active', active: true, service_count: 2 }] } }))
  await page.route('**/api/clusters', (route) => route.fulfill({ json: { items: [] } }))

  await page.goto('/destinations')
  await expect(page.getByText('Simulated Docker Engine').last()).toBeVisible()
  await expect(page.getByText('Demo inventory · host socket intentionally disconnected')).toBeVisible()
  await expect(page.getByText('1 ready destination')).toBeVisible()
})

test('issues turn failures into a prioritized recovery queue', async ({ page }) => {
  await mockDashboard(page)
  await page.route('**/api/issues', (route) => route.fulfill({ json: { generated_at: new Date().toISOString(), score: 72, counts: { critical: 1, warning: 1, total: 2 }, items: [
    { id: 'release:one', severity: 'critical', kind: 'release', title: 'Studio release failed', summary: 'The candidate did not pass readiness.', context: 'Production environment', suggestion: 'Inspect the release timeline and runtime output before retrying.', status: 'failed', occurred_at: new Date().toISOString(), href: '/projects/project-1/releases/release-1' },
    { id: 'route:one', severity: 'warning', kind: 'route', title: 'studio.example.test needs an operator action', summary: 'The route requires guided verification.', context: 'Studio', suggestion: 'Complete the protection step and verify it before promotion.', status: 'manual_action_required', occurred_at: new Date().toISOString(), href: '/routes?focus=route-1' },
  ] } }))

  await page.goto('/issues')
  await expect(page.getByRole('heading', { name: 'Issues that need a decision' })).toBeVisible()
  await expect(page.getByText('Studio release failed')).toBeVisible()
  await page.getByRole('button', { name: 'Warning' }).click()
  await expect(page.getByText('studio.example.test needs an operator action')).toBeVisible()
  await expect(page.getByText('Studio release failed')).toBeHidden()
  await page.getByRole('group', { name: 'Category' }).getByRole('button', { name: 'Releases' }).click()
  await expect(page.getByText('No issues match these filters')).toBeVisible()
  await page.getByRole('group', { name: 'Severity' }).getByRole('button', { name: 'Critical' }).click()
  await expect(page.getByText('Studio release failed')).toBeVisible()
  await expect(page.getByText('Showing 1 of 2 listed issues')).toBeVisible()
  await page.reload()
  await expect(page.getByRole('button', { name: 'Critical' })).toHaveAttribute('aria-pressed', 'true')
  await expect(page.getByRole('button', { name: 'Releases' })).toHaveAttribute('aria-pressed', 'true')
  await expect(page.getByText('studio.example.test needs an operator action')).toHaveCount(0)
})

test('VoidAuth routes stay visibly blocked and can be removed safely', async ({ page }) => {
  await mockDashboard(page)
  let removed = false
  const protectedRoute = {
    id: 'route-protected',
    environment_id: 'environment-1',
    service_name: 'app',
    domain: 'admin.example.test',
    path: '/console',
    tls_mode: 'acme',
    protection_mode: 'voidauth',
    allowed_groups: ['platform', 'security'],
    project_name: 'Studio',
    environment_name: 'Production',
    status: 'manual_action_required',
    desired_state: {},
    observed_state: {},
    manual_action: {
      workflow: 'guided_manual',
      blocking: true,
      target: 'admin.example.test/console',
      groups: ['platform', 'security'],
      steps: [
        'Create or update the matching ProxyAuth rule in VoidAuth.',
        'Apply the requested group policy and connect the rule to the Nginx route.',
        'Verify an anonymous request is challenged and an allowed user reaches the upstream.',
      ],
      verification: 'DEEPLOi keeps this route blocked until a supported machine-authentication contract can verify the result.',
    },
  }
  await page.route('**/api/environments', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/routes**', (route) => {
    if (route.request().method() === 'DELETE') {
      removed = true
      return route.fulfill({ json: { status: 'deleted', reconciled: null } })
    }
    return route.fulfill({ json: { items: removed ? [] : [protectedRoute] } })
  })

  await page.goto('/routes?focus=route-protected')
  await expect(page.getByRole('status', { name: 'VoidAuth action required' })).toContainText('Traffic remains blocked')
  await expect(page.getByText('Groups: platform, security')).toBeVisible()
  await expect(page.getByRole('button', { name: 'Preview' })).toBeDisabled()
  await expect(page.getByRole('button', { name: 'Reconcile' })).toBeDisabled()
  await page.setViewportSize({ width: 320, height: 800 })
  await page.reload()
  const overflow = await page.locator('html').evaluate((element) => element.scrollWidth - element.clientWidth)
  expect(overflow).toBeLessThanOrEqual(1)

  await page.getByRole('button', { name: 'Remove' }).click()
  const dialog = page.getByRole('dialog', { name: 'Remove managed route' })
  await expect(dialog).toContainText('admin.example.test/console')
  await dialog.getByRole('button', { name: 'Remove managed route' }).click()
  await expect(page.getByRole('heading', { name: 'No routes configured' })).toBeVisible()
})

test('settings shows automatic release checks and can redeploy only the configured demo', async ({ page }) => {
  await mockDashboard(page)
  const requests = []
  await page.route('**/api/updates', (route) => route.fulfill({ json: {
    enabled: true, current_version: '4.3.0', available: false, portainer_ready: true, demo_portainer_ready: true,
    release: { version: '4.3.0', notes_url: 'https://github.com/archways404/DEEPLOi/releases/tag/v4.3.0', checked_at: '2026-12-07T10:00:00Z' },
  } }))
  await page.route('**/api/updates/check', (route) => {
    requests.push('manual check')
    return route.fulfill({ status: 500, json: {} })
  })
  await page.route('**/api/updates/apply', (route) => {
    requests.push(route.request().postDataJSON())
    return route.fulfill({ status: 202, body: '' })
  })
  await page.goto('/settings')
  await expect(page.getByText('Installed version 4.3.0')).toBeVisible()
  await expect(page.getByRole('button', { name: 'Check for updates' })).toHaveCount(0)
  await expect(page.getByRole('button', { name: 'Review update' })).toHaveCount(0)
  await page.getByRole('button', { name: 'Update public demo' }).click()
  const dialog = page.getByRole('dialog', { name: 'Update the public demo?' })
  await expect(dialog).toContainText('ghcr.io/archways404/deplj:4.3.0')
  await dialog.getByRole('button', { name: 'Redeploy public demo' }).click()
  await expect(page.getByText(/Portainer accepted the demo redeploy/)).toBeVisible()
  expect(requests).toEqual([{ target: 'public_demo', version: '4.3.0', confirm: 'update:public-demo:4.3.0' }])
})

test('settings sends a test notification and shows deployment and backup delivery state', async ({ page }) => {
  await mockDashboard(page)
  let requested = false
  let reads = 0
  await page.route('**/api/diagnostics', (route) => route.fulfill({ json: {
    ready: true, release_ready: false, database: { available: true }, worker: { available: true },
    dependencies: [], port_range: { start: 22000, end: 22999 }, public_url: 'https://deploy.example.test',
  } }))
  await page.route('**/api/updates', (route) => route.fulfill({ json: {} }))
  await page.route('**/api/notifications', (route) => {
    reads++
    return route.fulfill({ json: { configured: true, approval_reminder_hours: 24, items: [
      ...(requested ? [{ id: 'test', event: 'notification.test', subject: 'DEEPLOi', path: '/settings', status: 'pending', attempts: 0, created_at: 1700000000 }] : []),
      { id: 'deploy', event: 'deployment.docker.active', subject: 'Studio', scope: 'Production', path: '/projects/source/releases/release', status: 'delivered', attempts: 1, created_at: 1700000000 },
      { id: 'docker-review', event: 'deployment.docker.approval_pending', subject: 'Studio', scope: 'Production', path: '/projects/groups/group#project-releases', status: 'pending', attempts: 0, created_at: 1700000000 },
      { id: 'kube-review', event: 'deployment.kubernetes.approval_pending', subject: 'Studio', scope: 'Production', path: '/projects/groups/group#kubernetes-approvals', status: 'delivered', attempts: 1, created_at: 1700000000 },
      { id: 'kube-reminder', event: 'deployment.kubernetes.approval_reminder', subject: 'Studio', scope: 'Production', path: '/projects/groups/group#kubernetes-approvals', status: 'delivered', attempts: 1, created_at: 1700000000 },
      { id: 'backup', event: 'backup.offhost.failed', subject: 'Studio', path: '/projects/groups/group', status: 'failed', attempts: 4, last_error: 'Receiver returned HTTP 503', created_at: 1700000000 },
    ] } })
  })
  await page.route('**/api/notifications/test', (route) => {
    expect(route.request().method()).toBe('POST')
    requested = true
    return route.fulfill({ status: 202, json: {} })
  })
  await page.setViewportSize({ width: 320, height: 800 })
  await page.goto('/settings')
  const history = page.getByText('Deployment and backup notifications', { exact: true })
  await expect(history).toBeVisible()
  expect(reads).toBe(0)
  await history.click()
  const items = page.getByRole('list', { name: 'Recent notification deliveries' })
  const deploy = items.getByRole('listitem').filter({ hasText: 'Docker or Compose release promoted' })
  await expect(deploy).toContainText('Delivered')
  await expect(deploy.getByRole('link')).toHaveAttribute('href', '/projects/source/releases/release')
  const dockerApproval = items.getByRole('listitem').filter({ hasText: 'Docker or Compose release needs reviewers' })
  await expect(dockerApproval).toContainText('Pending')
  await expect(dockerApproval.getByRole('link')).toHaveAttribute('href', '/projects/groups/group#project-releases')
  const kubeApproval = items.getByRole('listitem').filter({ hasText: 'Kubernetes plan needs reviewers' })
  await expect(kubeApproval.getByRole('link')).toHaveAttribute('href', '/projects/groups/group#kubernetes-approvals')
  await expect(page.getByText('Pending approval reminders repeat every 24 hours.')).toBeVisible()
  const reminder = items.getByRole('listitem').filter({ hasText: 'Kubernetes approval reminder' })
  await expect(reminder.getByRole('link')).toHaveAttribute('href', '/projects/groups/group#kubernetes-approvals')
  const backup = items.getByRole('listitem').filter({ hasText: 'Off-host backup failed' })
  await expect(backup).toContainText('Receiver returned HTTP 503')
  await expect(backup.getByRole('link')).toHaveAttribute('href', '/projects/groups/group')
  await page.getByRole('button', { name: 'Send test notification' }).click()
  await expect(page.getByText('Test notification queued.')).toBeVisible()
  await expect(items.getByRole('listitem').filter({ hasText: 'Test notification' })).toContainText('Pending')
})

test('host trust controls remain release-gated until the owner confirms them', async ({ page }) => {
  await mockDashboard(page)
  let saved
  const attestations = {
    tls_proxy_restricted: false,
    managed_ports_firewalled: false,
    docker_authority_restricted: false,
    docker_config_protected: false,
  }
  await page.route('**/api/diagnostics', (route) => route.fulfill({ json: {
    ready: true,
    release_ready: false,
    database: { available: true },
    worker: { available: true },
    dependencies: [],
    gates: [{ id: 'trust-boundary', label: 'Host trust boundary', ready: false, detail: 'HTTPS origin; 0 of 4 host controls confirmed', required: true }],
    security_boundary: {
      ready: false,
      summary: 'HTTPS origin; 0 of 4 host controls confirmed',
      automatic: [{ id: 'public-url-tls', label: 'Public origin uses HTTPS', ready: true, detail: 'https://deploy.example.test' }],
      attestations,
      confirmed_by: null,
      confirmed_at: null,
    },
    public_url: 'https://deploy.example.test',
    host_address: '192.0.2.10',
    port_range: { start: 22000, end: 22999 },
    last_database_snapshot: null,
  } }))
  await page.route('**/api/security-boundary', async (route) => {
    saved = route.request().postDataJSON()
    await route.fulfill({ json: { ready: true, attestations: saved } })
  })

  await page.goto('/settings')
  await expect(page.getByRole('heading', { name: 'Production trust boundary' })).toBeVisible()
  for (const label of [
    'TLS proxy access is restricted',
    'Managed ports are firewalled',
    'Docker authority is restricted',
    'Docker credentials are protected',
  ]) await page.getByRole('checkbox', { name: new RegExp(label) }).check()
  await page.getByRole('button', { name: 'Save boundary declaration' }).click()
  await expect.poll(() => saved).toEqual({
    tls_proxy_restricted: true,
    managed_ports_firewalled: true,
    docker_authority_restricted: true,
    docker_config_protected: true,
  })
})

test('unused encrypted integrations can be removed through the GUI', async ({ page }) => {
  await mockDashboard(page)
  let removed = false
  await page.route('**/api/integrations**', (route) => {
    if (route.request().method() === 'DELETE') {
      removed = true
      return route.fulfill({ status: 204 })
    }
    return route.fulfill({ json: { items: removed ? [] : [{ id: 'github-private', kind: 'github', name: 'Private GitHub', base_url: 'https://api.github.com', status: 'connected' }] } })
  })
  await page.goto('/integrations')
  await page.getByRole('button', { name: 'Remove' }).click()
  const dialog = page.getByRole('dialog', { name: 'Remove integration' })
  await expect(dialog).toContainText('encrypted credential')
  await dialog.getByRole('button', { name: 'Remove integration' }).click()
  await expect.poll(() => removed).toBe(true)
  await expect(page.getByText('not configured', { exact: false }).first()).toBeVisible()
})

test('CheckGate environments can be added and tested without displaying the SDK key', async ({ page }) => {
  await mockDashboard(page)
  let connection
  let checked = false
  await page.route('**/api/integrations', async (route) => {
    if (route.request().method() === 'POST') {
      connection = route.request().postDataJSON()
      return route.fulfill({ status: 201, json: { id: 'checkgate-prod' } })
    }
    const items = connection ? [{
      id: 'checkgate-prod', kind: connection.kind, name: connection.name, base_url: connection.base_url,
      status: checked ? 'connected' : 'not_tested',
      checkgate_snapshot: checked ? '1 flag in the environment snapshot' : null,
    }] : []
    return route.fulfill({ json: { items } })
  })
  await page.route('**/api/integrations/checkgate-prod/test', (route) => {
    checked = true
    return route.fulfill({ json: { status: 'connected' } })
  })
  await page.goto('/integrations')
  await page.getByRole('heading', { name: 'CheckGate', exact: true }).locator('..').getByRole('button', { name: 'Connect' }).click()
  const dialog = page.getByRole('dialog', { name: 'Add CheckGate environment' })
  await dialog.getByLabel('Connection name').fill('Production flags')
  await dialog.getByLabel('CheckGate URL').fill('https://flags.example.test')
  await expect(dialog.getByRole('button', { name: 'Save connection' })).toBeDisabled()
  await dialog.getByLabel('CheckGate SDK key').fill('fixture-sdk-key')
  await dialog.getByRole('button', { name: 'Save connection' }).click()
  await expect(dialog).toBeHidden()
  expect(connection).toEqual({ kind: 'checkgate', name: 'Production flags', base_url: 'https://flags.example.test', credential: 'fixture-sdk-key' })
  const card = page.getByRole('heading', { name: 'Production flags' }).locator('..')
  await card.getByRole('button', { name: 'Test' }).click()
  await expect(card).toContainText('1 flag in the environment snapshot')
  await expect(card.getByRole('link', { name: 'Open CheckGate' })).toHaveAttribute('href', 'https://flags.example.test')
  await card.getByRole('button', { name: 'Configure' }).click()
  const edit = page.getByRole('dialog', { name: 'Configure CheckGate' })
  await expect(edit.getByLabel('CheckGate SDK key')).toHaveValue('')
  await edit.getByLabel('CheckGate URL').fill('https://other.example.test')
  await expect(edit.getByRole('button', { name: 'Save connection' })).toBeDisabled()
})

test('a source shows recent GitHub push outcomes and links to the queued release', async ({ page }) => {
  await mockDashboard(page)
  const project = {
    id: 'project-1', name: 'Studio', slug: 'studio', status: 'configured',
    repository: { provider: 'github', owner: 'northstar', name: 'studio', clone_url: 'https://github.com/northstar/studio.git', default_branch: 'main' },
  }
  await page.route('**/api/projects/project-1', (route) => route.fulfill({ json: project }))
  await page.route('**/api/integrations', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/secrets?scope_id=project-1', (route) => route.fulfill({ json: { items: [
    { scope_type: 'project', name: 'github_webhook_secret' },
  ] } }))
  let historyRequests = 0
  await page.route('**/api/projects/project-1/webhook-deliveries', (route) => {
    historyRequests++
    return route.fulfill({ json: { items: [
      { delivery_id: 'accepted-delivery', ref_name: 'refs/heads/main', commit_sha: 'a'.repeat(40), result: 'queued', release_id: 'release-1', received_at: '2026-12-04T10:00:00Z' },
      { delivery_id: 'skipped-delivery', ref_name: 'refs/heads/feature/preview', commit_sha: 'b'.repeat(40), result: 'ignored_no_environment', received_at: '2026-12-04T09:00:00Z' },
    ] } })
  })

  await page.setViewportSize({ width: 320, height: 800 })
  await page.goto('/projects/project-1/settings')
  const history = page.getByText('Recent push deliveries', { exact: true })
  await expect(history).toBeVisible()
  expect(historyRequests).toBe(0)
  await history.click()
  const items = page.getByRole('list', { name: 'Push deliveries' }).getByRole('listitem')
  await expect(items).toHaveCount(2)
  await expect(items.first()).toContainText('Docker release queued')
  await expect(items.first().getByRole('link', { name: 'Open release' })).toHaveAttribute('href', '/projects/project-1/releases/release-1')
  await expect(items.last()).toContainText('No matching push environment')
  await expect(items.last()).toContainText('feature/preview')
  await page.getByRole('button', { name: 'Refresh deliveries' }).click()
  await expect.poll(() => historyRequests).toBeGreaterThan(1)
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(320)
})

test('a GitHub device code completes while browser OAuth stays available', async ({ page }) => {
  await mockDashboard(page)
  let polls = 0
  await page.route('**/api/integrations', (route) => route.fulfill({ json: {
    github_device_enabled: true, github_oauth_enabled: true,
    items: polls > 1 ? [{ id: 'github-device', kind: 'github', name: 'GitHub @device-user', github_oauth: true }] : [],
  } }))
  await page.route('**/api/integrations/github/device/start', (route) => {
    expect(route.request().headers()['x-csrf-token']).toBe('test-csrf')
    return route.fulfill({ json: { id: 'flow', user_code: 'TEST-CODE', retry_after: 1 } })
  })
  await page.route('**/api/integrations/github/device/flow', (route) => {
    if (route.request().method() === 'DELETE') return route.fulfill({ status: 204 })
    polls += 1
    return route.fulfill({ json: polls === 1 ? { status: 'pending', retry_after: 1 } : { status: 'connected' } })
  })
  await page.goto('/integrations')
  await expect(page.getByRole('button', { name: 'Connect with GitHub', exact: true })).toBeVisible()
  await page.getByRole('button', { name: 'Connect GitHub with a code' }).click()
  const modal = page.getByRole('dialog', { name: 'Connect GitHub with a code' })
  await expect(modal.getByText('TEST-CODE')).toBeVisible()
  await expect(modal.getByRole('link', { name: 'Open GitHub in a new tab' })).toHaveAttribute('href', 'https://github.com/login/device')
  await expect(modal.getByText('GitHub account connected.')).toBeVisible()
  await modal.getByRole('button', { name: 'Done' }).click()
  await expect(page.getByRole('heading', { name: 'GitHub @device-user' })).toBeVisible()
})

test('an owner connects GitHub through OAuth and can still add a token', async ({ page }) => {
  await mockDashboard(page)
  let connected = false
  await page.route('**/api/integrations', (route) => route.fulfill({ json: {
    github_oauth_enabled: true,
    items: connected ? [{ id: 'github-oauth', kind: 'github', name: 'GitHub @octocat', github_oauth: true }] : [],
  } }))
  await page.route('**/api/integrations/github/oauth/start', (route) => {
    expect(route.request().method()).toBe('POST')
    expect(route.request().headers()['x-csrf-token']).toBe('test-csrf')
    return route.fulfill({ json: { url: 'https://github.com/login/oauth/authorize?state=fixture' } })
  })
  await page.route('https://github.com/login/oauth/authorize?state=fixture', (route) => {
    connected = true
    return route.fulfill({ status: 303, headers: { location: new URL('/integrations?github_oauth=connected', page.url()).href } })
  })
  await page.goto('/integrations')
  await expect(page.getByRole('button', { name: 'Add GitHub token' })).toBeVisible()
  await page.getByRole('button', { name: 'Connect with GitHub' }).click()
  await expect(page.getByText('GitHub account connected.', { exact: true })).toBeVisible()
  await expect(page.getByRole('heading', { name: 'GitHub @octocat' })).toBeVisible()
  await expect(page.getByRole('button', { name: 'Reconnect via GitHub' })).toBeVisible()
})

test('multiple GitHub accounts can be saved and a private repository attached to a project', async ({ page }) => {
  await mockDashboard(page)
  const accounts = [{ id: 'github-personal', kind: 'github', name: 'Personal GitHub' }]
  let projectPayload
  await page.route('**/api/integrations', (route) => {
    if (route.request().method() === 'POST') {
      expect(route.request().postDataJSON()).toEqual({
        kind: 'github', name: 'Team GitHub', base_url: 'https://api.github.com', credential: 'fixture-token',
      })
      accounts.push({ id: 'github-team', kind: 'github', name: 'Team GitHub' })
      return route.fulfill({ status: 201, json: { id: 'github-team' } })
    }
    return route.fulfill({ json: { items: accounts } })
  })
  await page.route('**/api/integrations/github-team/repositories?page=1', (route) => route.fulfill({ json: {
    items: [{ id: 1, owner: { login: 'northstar' }, name: 'docs', private: false, default_branch: 'main' }],
    has_next: true,
  } }))
  await page.route('**/api/integrations/github-team/repositories?page=2', (route) => route.fulfill({ json: {
    items: [{ id: 2, owner: { login: 'northstar' }, name: 'api', private: true, default_branch: 'trunk' }],
    has_next: false,
  } }))
  await page.route('**/api/project-groups/group-1', (route) => route.fulfill({ json: {
    project: { id: 'group-1', name: 'Studio' }, sources: [], environments: [], recent_releases: [],
  } }))
  await page.route('**/api/projects', (route) => {
    if (route.request().method() === 'POST') {
      projectPayload = route.request().postDataJSON()
      return route.fulfill({ status: 201, json: { id: 'project-1' } })
    }
    return route.fulfill({ json: { items: [] } })
  })
  await page.route('**/api/projects/project-1', (route) => route.fulfill({ json: {
    id: 'project-1', name: 'api', repository: { owner: 'northstar', name: 'api' },
  } }))
  await page.route('**/api/projects/project-1/environments', (route) => route.fulfill({ json: { items: [] } }))

  await page.goto('/integrations')
  await page.getByRole('button', { name: 'Add GitHub account' }).click()
  const form = page.getByRole('dialog', { name: 'Add GitHub account' })
  await form.getByLabel('Connection name').fill('Team GitHub')
  await form.getByLabel('GitHub personal access token').fill('fixture-token')
  await form.getByRole('button', { name: 'Save connection' }).click()
  await expect(page.getByRole('heading', { name: 'Team GitHub' })).toBeVisible()
  await expect(page.getByRole('heading', { name: 'Personal GitHub' })).toBeVisible()

  await page.goto('/projects/groups/group-1')
  await page.getByRole('link', { name: 'Add repository' }).click()
  await page.getByRole('button', { name: 'Browse GitHub repositories' }).click()
  const picker = page.getByRole('dialog', { name: 'Choose a GitHub repository' })
  await picker.getByRole('button', { name: /^GitHub account/ }).click()
  await picker.getByRole('option', { name: 'Team GitHub' }).click()
  await expect(picker.getByRole('button', { name: /northstar\/docs/ })).toBeVisible()
  await picker.getByRole('button', { name: 'Next' }).click()
  await picker.getByRole('button', { name: /northstar\/api/ }).click()
  await expect(picker).toBeHidden()
  await expect(page.getByLabel('Default branch')).toHaveValue('trunk')
  await expect(page.getByLabel('Private repository')).toBeChecked()
  for (let step = 0; step < 3; step++) {
    await page.getByRole('button', { name: /Continue/ }).click()
  }
  await page.getByRole('button', { name: /Import source/ }).click()
  await expect.poll(() => projectPayload?.group_id).toBe('group-1')
  expect(projectPayload.repository).toEqual({
    provider: 'github', owner: 'northstar', name: 'api', clone_url: 'https://github.com/northstar/api.git',
    private: true, default_branch: 'trunk', integration_id: 'github-team',
  })
  expect(projectPayload.initial_environment.branch_pattern).toBe('trunk')
})

test('a digest-pinned OCI image can be imported without a Git repository', async ({ page }) => {
  await mockDashboard(page)
  const digest = 'b5047b9b76845eac124358373c6852377c52e4b05834a47647e955dd91cb8f1e'
  const image = `ghcr.io/acme/payments@sha256:${digest}`
  let projectPayload
  await page.route('**/api/projects', async (route) => {
    if (route.request().method() === 'POST') {
      projectPayload = route.request().postDataJSON()
      return route.fulfill({ status: 201, json: { id: 'project-oci-1' } })
    }
    return route.fulfill({ json: { items: [] } })
  })
  await page.route('**/api/projects/project-oci-1/environments', async (route) => {
    await route.fulfill({ json: { items: [] } })
  })
  await page.route('**/api/projects/project-oci-1', (route) => route.fulfill({ json: { id: 'project-oci-1', name: 'Payments', status: 'configured', repository: { provider: 'oci', owner: 'registry', name: 'ghcr.io/acme/payments' }, source_strategy: { kind: 'image', image, runtime_port: 8080 } } }))

  await page.goto('/projects/import?strategy=image')
  await page.getByLabel('Project name').fill('Payments')
  await page.getByLabel('OCI image with sha256 digest').fill(image)
  await page.getByRole('button', { name: /Continue/ }).click()
  await page.getByLabel('Container port').fill('8080')
  await page.getByRole('button', { name: /Continue/ }).click()
  await page.getByRole('button', { name: /Continue/ }).click()
  await expect(page.getByRole('heading', { name: 'Review import' })).toBeVisible()
  const reference = page.getByText(image, { exact: true })
  for (const width of [1280, 390]) {
    await page.setViewportSize({ width, height: 900 })
    await expect(reference).toBeVisible()
    const overflows = await reference.evaluate((element) => {
      const range = document.createRange()
      range.selectNodeContents(element)
      const bounds = element.getBoundingClientRect()
      return [...range.getClientRects()].some((line) => line.right > bounds.right + 1)
    })
    expect(overflows, `Image digest wraps within its review card at ${width}px`).toBe(false)
  }
  await page.getByRole('button', { name: /Import source/ }).click()

  await expect.poll(() => projectPayload?.source_strategy?.kind).toBe('image')
  expect(projectPayload.initial_environment.trigger_mode).toBe('manual')
  expect(projectPayload.repository.provider).toBe('oci')
  expect(projectPayload.repository.clone_url).toBe(`oci://${image}`)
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
  await page.getByLabel('Confirm password').fill('a different password')
  await page.getByRole('button', { name: 'Continue', exact: true }).click()
  await expect(page.getByText('Enter the same password again.')).toBeVisible()
  await page.getByLabel('Confirm password').fill('correct horse battery staple')
  await page.getByRole('button', { name: 'Continue', exact: true }).click()
  await expect(page.getByRole('heading', { name: 'Confirm your connection' })).toBeVisible()
  await page.getByRole('button', { name: 'Create owner and continue' }).click()
  await expect(page.getByRole('heading', { name: 'Overview', exact: true })).toBeVisible()
})

test('first-run Full setup opens the reviewed k3s install with the claimed host address', async ({ page }) => {
  await mockDashboard(page, false)
  await page.route('**/api/bootstrap', (route) => route.fulfill({ json: { ...bootstrap, configured: false, full_setup: true } }))
  await page.route('**/api/setup', (route) => route.fulfill({ json: { user: { id: 'owner-1', username: 'owner', role: 'owner' }, csrf_token: 'test-csrf' } }))
  await page.route('**/api/clusters', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/managed-host/status', (route) => route.fulfill({ json: { available: true } }))
  await page.goto('/setup')
  await page.getByLabel('First-run setup token').fill('a-test-only-first-run-token-value')
  await page.getByLabel('Owner username').fill('owner')
  await page.getByLabel('Owner password').fill('correct horse battery staple')
  await page.getByLabel('Confirm password').fill('correct horse battery staple')
  await page.getByRole('button', { name: 'Continue', exact: true }).click()
  await page.getByLabel('Deployment host address').fill('192.0.2.42')
  await page.getByRole('button', { name: 'Create owner and continue' }).click()
  const installer = page.getByRole('dialog', { name: 'Install a DEEPLOi-managed local cluster' })
  await expect(installer).toBeVisible()
  await expect(installer.getByLabel('Advertise IPv4 address')).toHaveValue('192.0.2.42')
})

test('deployment inspection shows placement, ports, and readiness history', async ({ page }) => {
  await mockDashboard(page)
  const deployment = { id: 'deployment-1', project_id: 'project-1', project_name: 'Studio', environment_name: 'Production', docker_destination_name: 'Edge Docker', runtime_name: 'studio-prod', release_id: 'release-1', status: 'active', active: true, engine: 'docker', service_count: 2, commit_sha: 'abc123456789' }
  await page.route('**/api/deployments', (route) => route.fulfill({ json: { items: [deployment] } }))
  await page.route('**/api/jobs', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/deployments/deployment-1', (route) => route.fulfill({ json: {
    deployment,
    services: [{ id: 'web', name: 'web', host_port: 22001, host_address: '192.0.2.10', internal_port: 8080, health_status: 'healthy' }, { id: 'worker', name: 'worker', host_port: 0, health_status: 'running' }],
    health_checks: [{ id: 1, target: 'http://192.0.2.10:22001/ready', status: 'healthy', status_code: 200, latency_ms: 0, checked_at: '2026-01-01T10:00:00Z' }],
  } }))
  await page.route('**/api/deployments/deployment-1/logs?*', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/deployments/deployment-1/logs/events?*', (route) => route.fulfill({ contentType: 'text/event-stream', body: '' }))

  await page.goto('/deployments')
  await page.getByRole('button', { name: 'Inspect' }).click()
  const inspection = page.getByRole('region', { name: 'Studio deployment' })
  await expect(inspection.getByText('Edge Docker')).toBeVisible()
  await expect(inspection.getByText('192.0.2.10:22001 → 8080')).toBeVisible()
  await expect(inspection.getByText('No published port')).toBeVisible()
  await expect(inspection.getByText(/HTTP 200 \/ 0 ms/)).toBeVisible()
  await expect(inspection.getByRole('link', { name: 'Open release' })).toHaveAttribute('href', '/projects/project-1/releases/release-1')
  await page.reload()
  await expect(inspection).toBeVisible()
  await inspection.getByRole('button', { name: 'Open logs' }).click()
  await expect(page).toHaveURL(/\/deployments\?focus=deployment-1$/)
  await expect(page.getByRole('region', { name: 'Terminal panel' })).toBeVisible()
})

test('deployment logs in the terminal panel follow shareable URLs and browser navigation', async ({ page }) => {
  await mockDashboard(page)
  await page.route('**/api/deployments', (route) => route.fulfill({ json: { items: [{
    id: 'deployment-1', project_name: 'Studio', environment_name: 'Production', status: 'active',
    active: true, commit_sha: 'abc123456789', engine: 'docker', service_count: 1,
  }] } }))
  await page.route('**/api/jobs', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/deployments/deployment-1/logs?*', (route) => route.fulfill({ json: {
    items: [{ source: 'web', available: true, logs: 'INFO Runtime ready' }],
  } }))
  await page.route('**/api/deployments/deployment-1/logs/events?*', (route) => route.fulfill({ contentType: 'text/event-stream', body: '' }))

  await page.goto('/deployments?from=issues')
  await page.getByRole('button', { name: 'Logs', exact: true }).click()
  const panel = page.getByRole('region', { name: 'Terminal panel' })
  await expect(page).toHaveURL(/from=issues&focus=deployment-1$/)
  await expect(panel.getByText('Runtime ready')).toBeVisible()
  await expect(page.getByRole('dialog')).toHaveCount(0)
  await page.goBack()
  await expect(panel).toHaveCount(0)
  await page.goForward()
  await expect(panel).toBeVisible()
  await page.reload()
  await expect(panel.getByText('Runtime ready')).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(page).toHaveURL(/\/deployments\?from=issues$/)
})

test('activity shows failed jobs with or without a focused job', async ({ page }) => {
  await mockDashboard(page)
  await page.route('**/api/audit', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/jobs', (route) => route.fulfill({ json: { items: [{
    id: 'demo-job-failed', job_type: 'release.run', status: 'failed',
    attempts: 2, max_attempts: 5, updated_at: '2026-01-01T10:00:00Z',
    error_message: 'The sample image build failed.',
  }] } }))

  for (const suffix of ['', '?focus=missing-job', '?focus=demo-job-failed']) {
    await page.goto(`/activity${suffix}`)
    await expect(page.getByRole('heading', { name: 'Activity' })).toBeVisible()
    await expect(page.getByText('The sample image build failed.')).toHaveCount(1)
  }
})

test('activity narrows recent audit events by target and outcome', async ({ page }) => {
  await mockDashboard(page)
  const event = { actor_type: 'owner', target_type: 'route', created_at: '2026-01-01T10:00:00Z' }
  await page.route('**/api/audit', (route) => route.fulfill({ json: { items: [
    { ...event, id: 3, action: 'route.sync', target_id: 'edge-route-public', outcome: 'failed' },
    { ...event, id: 2, action: 'route.create', target_id: 'edge-route-public', outcome: 'success' },
    { ...event, id: 1, action: 'route.delete', target_id: null, outcome: 'failed' },
  ] } }))
  await page.route('**/api/jobs', (route) => route.fulfill({ json: { items: [] } }))
  await page.goto('/activity')

  const audit = page.getByRole('region', { name: 'Audit log' })
  await expect(audit.getByText('3 of 3 recent events')).toBeVisible()
  await audit.getByRole('searchbox', { name: 'Search audit events' }).fill('PUBLIC')
  await expect(audit.getByText('2 of 3 recent events')).toBeVisible()
  await audit.getByRole('button', { name: 'Outcome All outcomes' }).click()
  await audit.getByRole('option', { name: 'Failed' }).getByRole('button').click()
  await expect(audit.getByText('1 of 3 recent events')).toBeVisible()
  await expect(audit.getByText('route.sync')).toBeVisible()
  await audit.getByRole('searchbox').fill('missing target')
  await expect(audit.getByText('No matching audit events')).toBeVisible()
  await audit.getByRole('button', { name: 'Clear filters' }).click()
  await expect(audit.getByText('3 of 3 recent events')).toBeVisible()
})

test('activity can page through older audit events and keep the selected filter', async ({ page }) => {
  await mockDashboard(page)
  const event = { actor_type: 'owner', target_type: 'release', outcome: 'success', created_at: '2026-01-01T10:00:00Z' }
  await page.route('**/api/jobs', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/audit', (route) => route.fulfill({ json: {
    items: [{ ...event, id: 201, action: 'release.promote' }], next_before: '201',
  } }))
  await page.route('**/api/audit?before=201', (route) => route.fulfill({ json: {
    items: [{ ...event, id: 200, action: 'release.stage' }], next_before: null,
  } }))
  await page.goto('/activity')
  const audit = page.getByRole('region', { name: 'Audit log' })
  await expect(audit.getByText('release.promote')).toBeVisible()
  await audit.getByRole('searchbox').fill('release')
  await audit.getByRole('button', { name: 'Older' }).click()
  await expect(audit.getByText('release.stage')).toBeVisible()
  await expect(audit.getByRole('searchbox')).toHaveValue('release')
  await expect(audit.getByRole('button', { name: 'Older' })).toBeDisabled()
  await audit.getByRole('button', { name: 'Newer' }).click()
  await expect(audit.getByText('release.promote')).toBeVisible()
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
  await expect(page.getByText('INFO')).toBeVisible()
  await expect(page.getByText('status=200')).toBeVisible()
})

test('Kubernetes presents cluster health without requiring resource expertise', async ({ page }) => {
  await mockDashboard(page)
  let liveWorkerReplicas = 4
  await page.route('**/api/clusters', (route) => route.fulfill({ json: { items: [{ id: 'cluster-1', name: 'Edge k3s', provider: 'kubernetes', ownership_class: 'external', distribution: 'k3s', auth_mode: 'client_certificate', connection_capabilities: { distribution_detection: { distribution: 'k3s', source: 'server_version', confidence: 'strong', signal: 'k3s' } }, status: 'connected', kubernetes_version: 'v1.32.3+k3s1', node_count: 3, default_namespace: 'deplj-system', last_checked_at: new Date().toISOString() }] } }))
  await page.route('**/api/clusters/cluster-1/overview**', (route) => route.fulfill({ json: {
    observed_at: new Date().toISOString(),
    summary: { nodes: { total: 3, ready: 3 }, pods: { total: 20, ready: 19, warning: 1 }, deployments: { total: 7, ready: 6 }, statefulsets: 2, daemonsets: 2, services: 7, jobs: 4, horizontalpodautoscalers: 1 },
    capacity: { metrics_available: true, cpu_percent: 42, memory_percent: 61 },
    capabilities: { fixed_scaling: true, resource_metrics: true, automatic_scaling: true, detail: 'Resource metrics API is available; automatic scaling can evaluate utilization targets' },
    namespaces: [{ name: 'studio-prod', workloads: 4, services: 3, pods: 9 }],
    workloads: [
      { kind: 'Deployment', name: 'studio-worker', namespace: 'studio-prod', ready: 1, desired: 2, status: 'warning' },
      { kind: 'Deployment', name: 'app2-worker', namespace: 'unrelated', ready: 99, desired: 99, status: 'healthy' },
      { kind: 'Deployment', name: 'app2-worker', namespace: 'shared', ready: liveWorkerReplicas, desired: 6, status: 'warning' },
    ],
    nodes: [
      { name: 'edge-1', ready: true, status: 'healthy', pods: 10, internal_ip: '192.0.2.11', kubelet_version: 'v1.32.3+k3s1', architecture: 'amd64', operating_system: 'linux' },
      { name: 'edge-2', ready: true, status: 'healthy', pods: 6, internal_ip: '192.0.2.12', kubelet_version: 'v1.32.3+k3s1', architecture: 'arm64', operating_system: 'linux' },
      { name: 'edge-3', ready: true, status: 'healthy', pods: 4, internal_ip: '192.0.2.13', kubelet_version: 'v1.32.3+k3s1', architecture: 'amd64', operating_system: 'linux' },
    ],
    pods: [
      { name: 'studio-worker-a1', namespace: 'studio-prod', node: 'edge-1', phase: 'Running', ready: true, status: 'healthy', workload_kind: 'Deployment', workload: 'studio-worker' },
      { name: 'studio-worker-b2', namespace: 'studio-prod', node: 'edge-2', phase: 'Running', ready: false, status: 'warning', workload_kind: 'Deployment', workload: 'studio-worker' },
    ],
    autoscalers: [{ name: 'studio-web', namespace: 'studio-prod', target: 'studio-web', min_replicas: 2, max_replicas: 8, current_replicas: 3, desired_replicas: 4, scaling_active: true, status: 'healthy', metrics_available: true, metrics: [{ name: 'cpu', current_utilization: 82, target_utilization: 70 }] }, { name: 'app2-worker', namespace: 'shared', target: 'app2-worker', min_replicas: 3, max_replicas: 9, current_replicas: liveWorkerReplicas, desired_replicas: 6, scaling_active: true, metrics_available: true, metrics: [] }],
    issues: [{ severity: 'warning', title: 'Worker is below target', resource: 'studio-worker', detail: '1 of 2 instances are ready.', action: 'Inspect workload and pod logs' }],
  } }))
  await page.route('**/api/clusters/cluster-1/pods/studio-prod/studio-worker-a1/logs?tail=500', (route) => route.fulfill({ json: { cluster_id: 'cluster-1', cluster_name: 'Edge k3s', namespace: 'studio-prod', pod: 'studio-worker-a1', node: 'edge-1', phase: 'Running', containers: ['worker'], items: [{ source: 'studio-worker-a1', engine: 'kubernetes', available: true, logs: '2026-11-24T18:40:00.000Z INFO worker started\n2026-11-24T18:40:02.000Z WARN queue depth=18' }], truncated: false } }))
  await page.route('**/api/clusters/cluster-1/pods/studio-prod/studio-worker-a1/logs/events**', (route) => route.fulfill({ status: 200, contentType: 'text/event-stream', body: '' }))
  await page.route('**/api/clusters/cluster-1/applications', (route) => route.fulfill({ json: { items: [
    {
      id: 'app-1', application: 'app1', namespace: 'shared', manifest_hash: 'cafe1234beef5678',
      components: [
        { name: 'web', replicas: 2, scaling: { mode: 'fixed', desired_replicas: 2, min_replicas: 2, max_replicas: 2 } },
        { name: 'worker', replicas: 1, scaling: { mode: 'single', desired_replicas: 1, min_replicas: 1, max_replicas: 1 } },
      ],
      migrations: [],
      desired_state: { field_manager: 'deplj', force_conflicts: false, resources: [{ kind: 'Deployment', name: 'app1-web', desired_hash: 'hash-1' }, { kind: 'Deployment', name: 'app1-worker', desired_hash: 'hash-2' }] },
      observed_state: { ready: true, workloads: [{ name: 'app1-web', ready_replicas: 2, target_replicas: 2 }, { name: 'app1-worker', ready_replicas: 1, target_replicas: 1 }], autoscalers: [] },
      drift_state: { status: 'clear' }, status: 'ready', applied_at: new Date().toISOString(),
    },
    {
      id: 'app-2', application: 'app2', namespace: 'shared', manifest_hash: 'feed1234beef5678',
      components: [
        { name: 'api', replicas: 1, scaling: { mode: 'single', desired_replicas: 1, min_replicas: 1, max_replicas: 1 } },
        { name: 'web', replicas: 3, scaling: { mode: 'fixed', desired_replicas: 3, min_replicas: 3, max_replicas: 3 } },
        { name: 'worker', replicas: 3, scaling: { mode: 'automatic', desired_replicas: 3, min_replicas: 3, max_replicas: 9, cpu_utilization: 70 } },
      ],
      migrations: [],
      desired_state: { field_manager: 'deplj', force_conflicts: false, resources: [{ kind: 'Deployment', name: 'app2-api', desired_hash: 'hash-3' }, { kind: 'Deployment', name: 'app2-web', desired_hash: 'hash-4' }, { kind: 'Deployment', name: 'app2-worker', desired_hash: 'hash-5' }, { kind: 'HorizontalPodAutoscaler', name: 'app2-worker', desired_hash: 'hash-6' }] },
      observed_state: { ready: true, workloads: [{ name: 'app2-api', ready_replicas: 1, target_replicas: 1 }, { name: 'app2-web', ready_replicas: 3, target_replicas: 3 }, { name: 'app2-worker', ready_replicas: 3, target_replicas: 3 }], autoscalers: [{ identity: 'shared/HorizontalPodAutoscaler/app2-worker', name: 'app2-worker', current_replicas: 3, desired_replicas: 5 }] },
      drift_state: { status: 'clear' }, status: 'ready', applied_at: new Date().toISOString(),
    },
    {
      id: 'app-3', application: 'payments', namespace: 'payments-prod', manifest_hash: 'deadbeef12345678',
      components: [{ name: 'api', replicas: 1, scaling: { mode: 'single', desired_replicas: 1, min_replicas: 1, max_replicas: 1 } }], migrations: [],
      desired_state: { field_manager: 'deplj', force_conflicts: false, resources: [{ kind: 'Deployment', name: 'payments-api', desired_hash: 'hash-7' }] },
      observed_state: {}, drift_state: { status: 'blocked', code: 'ownership_conflict' }, status: 'failed', last_error: 'Kubernetes field ownership conflict during server-side apply; DEEPLOi did not force takeover', applied_at: null,
    },
  ] } }))

  await page.goto('/clusters')
  await expect(page.getByRole('heading', { name: 'Kubernetes' })).toBeVisible()
  await expect(page.getByText('External / k3s', { exact: true })).toBeVisible()
  const actions = page.getByRole('group', { name: 'Cluster actions' })
  await expect(actions.getByRole('button', { name: 'Test connection' })).toBeVisible()
  await expect(actions.getByRole('button', { name: 'Refresh' })).toBeVisible()
  await expect(page.getByText('Observed / Server Version', { exact: true })).toBeHidden()
  await page.getByText('Connection details', { exact: true }).click()
  await expect(page.getByText('Observed / Server Version', { exact: true })).toBeVisible()
  await expect(page.getByText('19 of 20 pods are ready')).toBeVisible()
  await expect(page.getByText('Worker is below target')).toBeVisible()
  await expect(page.getByRole('heading', { name: 'Automatic scaling' })).toBeVisible()
  await expect(page.getByText('3 current · 4 desired · range 2 to 8')).toBeVisible()
  await expect(page.getByText('CPU 82% / 70%')).toBeVisible()
  await expect(page.getByRole('heading', { name: 'Replica placement' })).toBeVisible()
  await expect(page.getByText('2 scheduler nodes currently carry these pods')).toBeVisible()
  await expect(page.getByText('studio-worker-a1')).toBeVisible()
  await expect(page.getByText('edge-2', { exact: true }).first()).toBeVisible()
  await page.getByRole('button', { name: 'Inspect logs' }).first().click()
  const podPanel = page.getByRole('region', { name: 'Terminal panel' })
  await expect(page.getByRole('dialog')).toHaveCount(0)
  await expect(podPanel).toContainText('Deployment / studio-worker')
  await expect(podPanel).toContainText('worker')
  const podTerminal = podPanel.getByRole('region', { name: 'kubernetes.studio-prod.studio-worker-a1 live terminal' })
  await expect(podTerminal.getByRole('log')).toContainText('worker started')
  await expect(podTerminal).toContainText('Known DEEPLOi secrets redacted')
  await expect(page.getByText('What these words mean')).toBeVisible()
  await expect(page.getByRole('heading', { name: 'Managed applications' })).toBeVisible()
  const app1Scaling = page.getByRole('list', { name: 'app1 component scaling' })
  const app1Web = app1Scaling.getByRole('listitem').filter({ hasText: 'web' })
  await expect(app1Web).toContainText('Fixed · 2')
  await expect(app1Web).toContainText('Recorded 2/2 ready')
  const app1Worker = app1Scaling.getByRole('listitem').filter({ hasText: 'worker' })
  await expect(app1Worker).toContainText('Single instance')
  await expect(app1Worker).toContainText('1/1 ready')
  const app2Scaling = page.getByRole('list', { name: 'app2 component scaling' })
  const app2Api = app2Scaling.getByRole('listitem').filter({ hasText: 'api' })
  await expect(app2Api).toContainText('Single instance')
  await expect(app2Api).toContainText('1/1 ready')
  const app2Web = app2Scaling.getByRole('listitem').filter({ hasText: 'web' })
  await expect(app2Web).toContainText('Fixed · 3')
  await expect(app2Web).toContainText('3/3 ready')
  const app2Worker = app2Scaling.getByRole('listitem').filter({ hasText: 'worker' })
  await expect(app2Worker).toContainText('Automatic · 3 to 9')
  await expect(app2Worker).toContainText('Live 4/6 ready')
  await expect(app2Worker).toContainText('Live HPA 4 → 6')
  await expect(page.getByText('4 desired resources')).toBeVisible()
  await expect(page.getByText('Ownership conflict', { exact: true })).toBeVisible()
  await expect(page.getByText('Apply blocked without force takeover')).toBeVisible()
  await podPanel.getByRole('button', { name: 'Collapse terminal panel' }).click()
  liveWorkerReplicas = 5
  await page.getByRole('button', { name: 'Refresh', exact: true }).click()
  await expect(app2Worker).toContainText('Live 5/6 ready')
  await expect(app2Worker).toContainText('Live HPA 5 → 6')
})

test('topology follows a request path and keeps a list alternative', async ({ page }) => {
  await mockDashboard(page)
  await page.route('**/api/clusters', (route) => route.fulfill({ json: { items: [{ id: 'cluster-1', name: 'Edge k3s', provider: 'k3s', status: 'connected', kubernetes_version: 'v1.37.2+k3s1', node_count: 1, server_url: 'https://k3s:6443' }] } }))
  await page.route('**/api/clusters/cluster-1/overview**', (route) => route.fulfill({ json: {
    observed_at: new Date().toISOString(),
    namespaces: [{ name: 'studio-prod', workloads: 2, services: 1, pods: 2 }],
    topology: {
      counts: { Ingress: 1, Service: 1, Deployment: 1, Pod: 2 },
      nodes: [
        { id: 'studio-prod/Ingress/studio', kind: 'Ingress', name: 'studio.example.test', namespace: 'studio-prod', status: 'healthy', detail: 'TLS · 1 path', lane: 'entry' },
        { id: 'studio-prod/Service/web', kind: 'Service', name: 'web', namespace: 'studio-prod', status: 'healthy', detail: 'ClusterIP :80', lane: 'network' },
        { id: 'studio-prod/Deployment/web', kind: 'Deployment', name: 'web', namespace: 'studio-prod', status: 'healthy', detail: '2/2 ready', lane: 'workload' },
        { id: 'studio-prod/Pod/web-good', kind: 'Pod', name: 'web-good', namespace: 'studio-prod', status: 'healthy', detail: 'Running', lane: 'runtime' },
        { id: 'studio-prod/Pod/web-bad', kind: 'Pod', name: 'web-bad', namespace: 'studio-prod', status: 'warning', detail: 'CrashLoopBackOff', lane: 'runtime' },
      ],
      edges: [
        { id: 'e1', source: 'studio-prod/Ingress/studio', target: 'studio-prod/Service/web', relationship: 'routes' },
        { id: 'e2', source: 'studio-prod/Service/web', target: 'studio-prod/Deployment/web', relationship: 'routes' },
        { id: 'e3', source: 'studio-prod/Deployment/web', target: 'studio-prod/Pod/web-good', relationship: 'owns' },
        { id: 'e4', source: 'studio-prod/Deployment/web', target: 'studio-prod/Pod/web-bad', relationship: 'owns' },
      ],
    },
  } }))

  await page.route('**/api/clusters/cluster-1/pods/studio-prod/web-bad/logs?*', (route) => route.fulfill({ json: {
    node: 'edge-1', containers: ['web'], items: [{ source: 'web-bad', available: true, logs: 'Required readiness setting missing' }],
  } }))
  await page.route('**/api/clusters/cluster-1/pods/studio-prod/web-bad/logs/events?*', (route) => route.fulfill({ contentType: 'text/event-stream', body: '' }))
  await page.goto('/topology')
  await expect(page.getByRole('heading', { name: 'Topology' })).toBeVisible()
  await expect(page.getByRole('button', { name: /Pod web-bad/ })).toBeVisible()
  await page.getByRole('button', { name: /Ingress studio/ }).click()
  const trace = page.getByRole('region', { name: 'Request path' })
  await expect(trace.getByText('CrashLoopBackOff')).toBeVisible()
  await trace.getByRole('button', { name: 'Open logs for web-bad' }).click()
  await expect(page.getByText('Required readiness setting missing')).toBeVisible()
  await page.getByRole('button', { name: 'Collapse terminal panel' }).click()
  await page.getByRole('button', { name: /Pod web-bad/ }).click()
  await expect(page.getByLabel('web-bad resource details')).toContainText('CrashLoopBackOff')
  await page.getByRole('button', { name: 'List' }).click()
  await expect(page.getByRole('table')).toContainText('studio.example.test')
  await page.getByRole('button', { name: 'Pods' }).click()
  await expect(page.getByRole('table').getByRole('row')).toHaveCount(3)
})

test('cluster connection validates embedded credentials and records external ownership', async ({ page }) => {
  await mockDashboard(page)
  let connected = false
  await page.unroute('**/api/clusters')
  await page.route('**/api/clusters', async (route) => {
    if (route.request().method() === 'POST') {
      const body = route.request().postDataJSON()
      expect(body.provider).toBe('kubernetes')
      expect(body.distribution).toBe('k3s')
      expect(body.server_url).toBeUndefined()
      expect(body.kubeconfig).toContain('token: test-token')
      connected = true
      return route.fulfill({ status: 201, json: { id: 'cluster-1' } })
    }
    return route.fulfill({ json: { items: connected ? [{ id: 'cluster-1', name: 'Lab cluster', provider: 'kubernetes', ownership_class: 'external', distribution: 'k3s', auth_mode: 'token', status: 'not_tested' }] : [] } })
  })
  await page.route('**/api/clusters/cluster-1/applications', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/clusters/cluster-1/overview**', (route) => route.fulfill({ json: { observed_at: new Date().toISOString(), summary: { nodes: { total: 0, ready: 0 }, pods: { total: 0, ready: 0, warning: 0 }, deployments: { total: 0, ready: 0 }, statefulsets: 0, daemonsets: 0, services: 0, jobs: 0 }, capacity: { metrics_available: false, detail: 'Not tested' }, namespaces: [], workloads: [], issues: [] } }))

  await page.setViewportSize({ width: 320, height: 480 })
  await page.goto('/clusters?connect=true')
  const dialog = page.getByRole('dialog', { name: 'Connect a Kubernetes control plane' })
  await expect(dialog).toContainText('Exec plugins')
  await dialog.getByText('Need to install k3s first?').click()
  await expect(dialog.getByRole('button', { name: 'Copy Read the kubeconfig' })).toBeVisible()
  await expectDialogToFit(dialog)
  await dialog.getByLabel('Cluster name').fill('Lab cluster')
  await dialog.getByRole('textbox', { name: /^Kubeconfig Embedded token/ }).fill('apiVersion: v1\nkind: Config\ncurrent-context: lab\nclusters:\n- name: lab\n  cluster:\n    server: https://192.0.2.10:6443\n    certificate-authority-data: Y2E=\ncontexts:\n- name: lab\n  context:\n    cluster: lab\n    user: operator\nusers:\n- name: operator\n  user:\n    token: test-token')
  await dialog.getByRole('button', { name: 'Validate and connect' }).click()
  await expect(dialog).toBeHidden()
  await expect(page.getByText('External / k3s', { exact: true })).toBeVisible()
})

test('disconnecting a cluster is explicit and never claims to destroy workloads', async ({ page }) => {
  await mockDashboard(page)
  let disconnected = false
  await page.unroute('**/api/clusters')
  await page.route('**/api/clusters', async (route) => {
    return route.fulfill({ json: { items: disconnected ? [] : [{ id: 'cluster-1', name: 'Edge k3s', provider: 'kubernetes', ownership_class: 'external', distribution: 'k3s', status: 'connected', node_count: 1 }] } })
  })
  await page.route('**/api/clusters/cluster-1', async (route) => {
    expect(route.request().method()).toBe('DELETE')
    disconnected = true
    return route.fulfill({ json: { disconnected: true, cluster_destroyed: false, external_resources_changed: false, removed_bookkeeping: { applications: 1, secrets: 1 } } })
  })
  await page.route('**/api/clusters/cluster-1/applications', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/clusters/cluster-1/overview**', (route) => route.fulfill({ json: { observed_at: new Date().toISOString(), summary: { nodes: { total: 1, ready: 1 }, pods: { total: 0, ready: 0, warning: 0 }, deployments: { total: 0, ready: 0 }, statefulsets: 0, daemonsets: 0, services: 0, jobs: 0 }, capacity: { metrics_available: false, detail: 'Not installed' }, namespaces: [], workloads: [], issues: [] } }))

  await page.goto('/clusters')
  await page.getByRole('button', { name: 'Disconnect', exact: true }).click()
  const dialog = page.getByRole('dialog', { name: 'Disconnect external cluster' })
  await expect(dialog).toContainText('Workloads remain running')
  await expect(dialog).toContainText('does not delete namespaces, workloads, services, volumes, nodes, or the cluster itself')
  await dialog.getByRole('button', { name: 'Disconnect cluster' }).click()
  await expect(page.getByRole('heading', { name: 'Connect a Kubernetes control plane' })).toBeVisible()
})

test('managed cluster ownership cannot fall through the external disconnect path', async ({ page }) => {
  await mockDashboard(page)
  await page.route('**/api/clusters', (route) => route.fulfill({ json: { items: [{ id: 'cluster-1', name: 'Managed home', provider: 'kubernetes', ownership_class: 'managed', distribution: 'k3s', status: 'connected', kubernetes_version: 'v1.37.2+k3s1', node_count: 1, managed_lifecycle: { helper_instance_id: 'helper-1', status: 'healthy', k3s_version: 'v1.37.2+k3s1', last_backup_at: null } }] } }))
  await page.route('**/api/clusters/cluster-1/applications', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/clusters/cluster-1/overview**', (route) => route.fulfill({ json: { observed_at: new Date().toISOString(), summary: { nodes: { total: 1, ready: 1 }, pods: { total: 0, ready: 0, warning: 0 }, deployments: { total: 0, ready: 0 }, statefulsets: 0, daemonsets: 0, services: 0, jobs: 0 }, capacity: { metrics_available: true, cpu_percent: 8, memory_percent: 14 }, namespaces: [], workloads: [], nodes: [{ name: 'managed-home', ready: true, pods: 0 }], pods: [], issues: [] } }))

  await page.goto('/clusters')
  await expect(page.getByText('Managed / k3s', { exact: true })).toBeVisible()
  await expect(page.getByText('Lifecycle healthy', { exact: true })).toBeVisible()
  await expect(page.getByText('Backup required', { exact: true })).toBeVisible()
  await expect(page.getByRole('button', { name: 'Disconnect' })).toBeDisabled()
})

test('managed local k3s installation is reviewed, confirmed, verified, and registered', async ({ page }) => {
  await mockDashboard(page)
  const planId = 'a'.repeat(64)
  const operationId = '018fa7e4-7b2a-7cc0-8b3e-9b98d2cc1f4a'
  let registeredClusterId
  await page.route('**/api/clusters', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/managed-host/status', (route) => route.fulfill({ json: { available: true, helper: { schema_version: 1, status: 'ready', instance_id: 'helper-1' } } }))
  await page.route('**/api/managed-host/preflight', (route) => route.fulfill({ json: {
    schema_version: 1,
    ready: true,
    mode: 'preflight',
    mutating: false,
    checks: [
      { id: 'platform', label: 'Linux host', status: 'pass', required: true, detail: 'Detected linux' },
      { id: 'storage', label: 'Durable storage capacity', status: 'pass', required: true, detail: '84 GiB available' },
      { id: 'ports', label: 'Required local ports are free', status: 'pass', required: true, detail: '6443, 6444, 10250, 2379, and 2380 are free' },
    ],
  } }))
  await page.route('**/api/managed-host/plan', async (route) => {
    expect(route.request().postDataJSON()).toEqual({ node_name: 'deplj-home', advertise_address: '192.168.1.30' })
    await route.fulfill({ json: {
      schema_version: 1,
      mode: 'install_plan',
      mutating: false,
      ready: true,
      plan_id: planId,
      target: { distribution: 'k3s', version: 'v1.37.2+k3s1', architecture: 'linux-amd64', sha256: '265b3ee6a3198ef14033c63ef46cbb32370d83795199fb6d1b01f21575eddbda' },
      actions: [
        { type: 'download_artifact', destination: '/var/lib/deplj-host/artifacts/k3s', sha256: '265b3e' },
        { type: 'write_file', destination: '/etc/rancher/k3s/config.yaml' },
        { type: 'manage_service', unit: 'k3s.service', action: 'daemon_reload_enable_queue_start' },
      ],
      blockers: [],
    } })
  })
  await page.route('**/api/managed-host/execute', async (route) => {
    expect(route.request().postDataJSON()).toEqual({
      node_name: 'deplj-home',
      advertise_address: '192.168.1.30',
      plan_id: planId,
      confirmation: `install:${planId}`,
    })
    await route.fulfill({ json: { operation_id: operationId, plan_id: planId, phase: 'service_start_queued', complete: false } })
  })
  let verifyAttempts = 0
  await page.route('**/api/managed-host/verify', async (route) => {
    expect(route.request().postDataJSON()).toEqual({
      operation_id: operationId,
      plan_id: planId,
      confirmation: `verify:${operationId}:${planId}`,
    })
    if (++verifyAttempts === 1) {
      await route.fulfill({ status: 409, json: { error: { message: 'K3s is not active yet. Check k3s.service on the host and retry acceptance.' } } })
      return
    }
    await route.fulfill({ json: { operation_id: operationId, plan_id: planId, phase: 'acceptance_verified', complete: false, checks: ['service_active', 'server_version', 'node_ready', 'pod_scheduled', 'cluster_dns', 'persistent_volume_replacement', 'resource_metrics', 'acceptance_cleanup'] } })
  })
  await page.route('**/api/managed-host/register', async (route) => {
    const body = route.request().postDataJSON()
    registeredClusterId = body.cluster_id
    expect(body).toEqual({
      cluster_id: registeredClusterId,
      name: 'Home k3s',
      operation_id: operationId,
      plan_id: planId,
      advertise_address: '192.168.1.30',
      confirmation: `register:${operationId}:${planId}:${registeredClusterId}`,
    })
    await route.fulfill({ status: 201, json: { id: registeredClusterId, ownership_class: 'managed', lifecycle_status: 'healthy', status: 'connected' } })
  })

  await page.setViewportSize({ width: 320, height: 900 })
  await page.goto('/clusters?install=true')
  const dialog = page.getByRole('dialog', { name: 'Install a DEEPLOi-managed local cluster' })
  await expect(dialog).toContainText('Review each host change')
  await expect(dialog.getByRole('list', { name: 'Managed cluster setup progress' })).toContainText('Host check')
  await dialog.getByRole('button', { name: 'Check host and build plan' }).click()
  await expect(dialog.getByText('3 checks from the target host')).toBeVisible()
  await expect(dialog.getByText('k3s v1.37.2+k3s1')).toBeVisible()
  await expect(dialog.getByText('/etc/rancher/k3s/config.yaml')).toBeVisible()
  await expect.poll(() => page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth)).toBe(true)
  await expect(dialog.getByRole('button', { name: 'Install the reviewed service' })).toBeDisabled()
  await dialog.getByLabel('Type the exact install confirmation').fill(`install:${planId}`)
  await dialog.getByRole('button', { name: 'Install the reviewed service' }).click()
  await expect(dialog.getByRole('heading', { name: 'K3s start requested' })).toBeVisible()
  await dialog.getByRole('button', { name: 'Run acceptance probes' }).click()
  await expect(dialog.getByText(/K3s is not active yet/)).toBeVisible()
  await expect(dialog.getByRole('heading', { name: 'K3s start requested' })).toBeVisible()
  await dialog.getByRole('button', { name: 'Run acceptance probes' }).click()
  await expect(dialog.getByRole('heading', { name: 'Cluster contract verified' })).toBeVisible()
  await expect(dialog.getByText('Persistent Volume Replacement')).toBeVisible()
  await dialog.getByRole('button', { name: 'Encrypt and register' }).click()
  await expect(dialog.getByRole('heading', { name: 'Managed cluster is ready' })).toBeVisible()
  await expect(dialog).toContainText('encrypted scoped credentials')
  expect(registeredClusterId).toMatch(/^[0-9a-f-]{36}$/)
})

test('managed local installation explains when the privileged helper is unavailable', async ({ page }) => {
  await mockDashboard(page)
  await page.route('**/api/clusters', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/managed-host/status', (route) => route.fulfill({ json: { available: false, detail: 'The DEEPLOi Full host helper is not reachable. Connect mode remains available.' } }))

  await page.goto('/clusters?install=true')
  const dialog = page.getByRole('dialog', { name: 'Install a DEEPLOi-managed local cluster' })
  await expect(dialog.getByRole('heading', { name: 'DEEPLOi Full is not attached to this control plane' })).toBeVisible()
  await expect(dialog).toContainText('Installing local k3s requires the root-owned helper socket')
})

test('a reviewed Kubernetes plan can be queued from the GUI', async ({ page }) => {
  await mockDashboard(page)
  await page.route('**/api/clusters', (route) => route.fulfill({ json: { demo_mode: true, items: [{ id: 'cluster-1', name: 'Edge k3s', provider: 'k3s', status: 'connected', kubernetes_version: 'v1.32.3+k3s1', node_count: 3, default_namespace: 'deplj-system', last_checked_at: new Date().toISOString() }] } }))
  await page.route('**/api/clusters/cluster-1/overview**', (route) => route.fulfill({ json: { observed_at: new Date().toISOString(), summary: { nodes: { total: 3, ready: 3 }, pods: { total: 8, ready: 8, warning: 0 }, deployments: { total: 2, ready: 2 }, statefulsets: 1, daemonsets: 1, services: 3, jobs: 1 }, capacity: { metrics_available: false, detail: 'Metrics Server not installed' }, namespaces: [], workloads: [], issues: [] } }))
  await page.route('**/api/clusters/cluster-1/metrics-server/plan', (route) => route.fulfill({ json: { cluster_id: 'cluster-1', cluster_name: 'Edge k3s', provider: 'k3s', ownership: 'external', kubernetes_version: 'v1.32.3+k3s1', compatible: true, requires_explicit_action: true, release: { version: 'v0.8.1', manifest_url: 'https://github.com/kubernetes-sigs/metrics-server/releases/download/v0.8.1/components.yaml', sha256: '4a672c4891902573a3ff753cece5de1bf1f55dd053403dfec39df9d1636b7ff1', file: 'metrics-server-v0.8.1-components.yaml' }, detail: 'Review the upstream manifest and kubectl diff before explicitly applying it. DEEPLOi will not run these commands on an external cluster.', steps: ['curl -fL manifest -o metrics.yaml', 'sha256sum -c metrics.yaml', 'kubectl diff -f metrics.yaml', 'kubectl apply -f metrics.yaml'] } }))
  await page.route('**/api/clusters/cluster-1/applications', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/applications/plan', (route) => route.fulfill({ json: { application: 'studio', namespace: 'studio-prod', production_ready: false, components: [{ name: 'web', role: 'stateless', workload: 'Deployment', replicas: 2, scaling: { mode: 'automatic', desired_replicas: 2, min_replicas: 2, max_replicas: 8, cpu_utilization: null, memory_utilization: 75 }, resources: { requests: { memory: '256Mi' }, limits: { cpu: '1', memory: '512Mi' } }, update_behavior: 'rolling update' }], migrations: [], warnings: ['web uses a mutable image reference'], manifest_yaml: 'apiVersion: autoscaling/v2\nkind: HorizontalPodAutoscaler\n# ' + 'long-registry-path/'.repeat(20) } }))
  await page.route('**/api/applications/scaling', async (route) => {
    const body = route.request().postDataJSON()
    expect(body.service).toBe('web')
    expect(body.scaling).toMatchObject({ mode: 'fixed', replicas: 4 })
    await route.fulfill({ json: { manifest: 'apiVersion: deplj.io/v1alpha1\nkind: Application\nmetadata:\n  name: studio\nspec:\n  services:\n    - name: web\n      image: example/web:latest\n      scaling:\n        mode: fixed\n        replicas: 4', plan: { application: 'studio', namespace: 'studio-prod', production_ready: false, components: [{ name: 'web', role: 'stateless', workload: 'Deployment', replicas: 4, scaling: { mode: 'fixed', desired_replicas: 4, min_replicas: 4, max_replicas: 4, cpu_utilization: null, memory_utilization: null }, resources: { requests: { memory: '256Mi' }, limits: { cpu: '1', memory: '512Mi' } }, update_behavior: 'rolling update' }], migrations: [], warnings: ['web uses a mutable image reference'], manifest_yaml: 'apiVersion: apps/v1\nkind: Deployment' } } })
  })
  await page.route('**/api/clusters/cluster-1/applications/apply', async (route) => {
    expect(route.request().postDataJSON().manifest).toContain('kind: Application')
    await route.fulfill({ status: 202, json: { id: 'application-1', job_id: 'job-apply-1', status: 'queued' } })
  })

  await page.setViewportSize({ width: 320, height: 480 })
  await page.goto('/clusters')
  await page.getByRole('button', { name: 'Review Metrics Server plan' }).click()
  await expect(page.getByText('v0.8.1 selected for v1.32.3+k3s1')).toBeVisible()
  await expect(page.getByText('4a672c4891902573a3ff753cece5de1bf1f55dd053403dfec39df9d1636b7ff1')).toBeVisible()
  await expect(page.getByText('External clusters are never changed silently.')).toBeVisible()
  await expectDialogToFit(page.getByRole('dialog', { name: 'Review Metrics Server setup' }))
  await page.getByRole('dialog').getByRole('button', { name: 'Close', exact: true }).click()
  await page.goto('/clusters?plan=true')
  await page.getByRole('button', { name: 'Validate and render' }).click()
  await expect(page.getByText('Valid application plan')).toBeVisible()
  await expect(page.getByText('Automatic · 2 to 8')).toBeVisible()
  await expect(page.getByText('Memory 75%')).toBeVisible()
  await expect(page.getByRole('spinbutton', { name: 'CPU target (%)', exact: true })).toHaveValue('')
  await expect(page.getByRole('textbox', { name: 'CPU request', exact: true })).toHaveValue('')
  await expect(page.getByRole('heading', { name: 'Component scaling' })).toBeVisible()
  await page.getByText('Generated Kubernetes YAML').click()
  await expect(page.getByText('HorizontalPodAutoscaler')).toBeVisible()
  await expectDialogToFit(page.getByRole('dialog', { name: 'Plan and apply an application' }))
  await page.setViewportSize({ width: 1280, height: 720 })
  await page.getByRole('button', { name: /web scaling mode Automatic scaling/ }).click()
  await page.getByRole('option', { name: /Fixed replicas/ }).getByRole('button').click()
  await page.getByRole('spinbutton', { name: 'Replicas', exact: true }).fill('4')
  await page.getByRole('button', { name: 'Update web' }).click()
  await expect(page.getByText('Fixed · 4')).toBeVisible()
  await page.getByLabel('deplj.yaml').press('End')
  await page.getByLabel('deplj.yaml').press('Enter')
  await expect(page.getByRole('button', { name: 'Apply to cluster' })).toBeDisabled()
  await page.getByRole('button', { name: 'Validate and render' }).click()
  await page.getByRole('button', { name: 'Apply to cluster' }).click()
  await expect(page.getByText('Application queued')).toBeVisible()
  await expect(page.getByText('job job-apply-1')).toBeVisible()
})

test('deployment output opens as a live terminal instead of a text block', async ({ page }) => {
  await mockDashboard(page)
  const logs = Array.from({ length: 60 }, (_, index) => `INFO Line ${index + 1}`).concat('2026-11-24T10:00:00.000Z INFO GET /ready status=200').join('\n')
  await page.route('**/api/deployments', (route) => route.fulfill({ json: { items: [{ id: 'deployment-1', project_name: 'Studio', environment_name: 'production', commit_sha: '1234567890abcdef', engine: 'docker', service_count: 1, status: 'active', active: true }] } }))
  await page.route('**/api/jobs', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/deployments/deployment-1/logs?tail=500', (route) => route.fulfill({ json: { items: [{ source: 'studio-api', available: true, logs }] } }))
  await page.route('**/api/deployments/deployment-1/logs/events**', (route) => route.fulfill({ status: 200, contentType: 'text/event-stream', body: '' }))

  await page.goto('/deployments')
  await page.getByRole('button', { name: 'Logs' }).click()
  await expect(page.getByRole('dialog')).toHaveCount(0)
  await expect(page.getByRole('button', { name: 'Pause' })).toBeVisible()
  const follow = page.getByRole('button', { name: 'Follow' })
  const output = page.getByRole('log', { name: 'Log output' })
  await expect(follow).toHaveAttribute('aria-pressed', 'true')
  await expect(page.getByText('status=200')).toBeVisible()
  await expect.poll(() => output.evaluate((node) => node.scrollTop)).toBeGreaterThan(0)
  await output.focus()
  await page.keyboard.press('Home')
  await expect(follow).toHaveAttribute('aria-pressed', 'false')
  await expect(output).toHaveAttribute('aria-live', 'off')
  await expect.poll(() => output.evaluate((node) => node.scrollTop)).toBe(0)
  await follow.click()
  await expect(follow).toHaveAttribute('aria-pressed', 'true')
  await expect.poll(() => output.evaluate((node) => node.scrollHeight - node.clientHeight - node.scrollTop)).toBeLessThan(2)

  const panel = page.getByRole('region', { name: 'Terminal panel' })
  const toggle = page.getByRole('button', { name: 'Toggle terminal panel' })
  const main = page.getByRole('main')
  await expect(panel.getByRole('log')).toContainText('status=200')
  await expect(toggle).toHaveAttribute('aria-expanded', 'true')
  const workspaceHeight = await main.evaluate((element) => element.clientHeight)
  const separator = panel.getByRole('separator', { name: 'Resize terminal panel' })
  await separator.press('ArrowUp')
  await expect(separator).toHaveAttribute('aria-valuenow', '47')
  expect(await main.evaluate((element) => element.clientHeight)).toBeLessThan(workspaceHeight)
  const grip = await separator.boundingBox()
  await page.mouse.move(grip.x + grip.width / 2, grip.y + grip.height / 2)
  await page.mouse.down()
  await page.mouse.move(grip.x + grip.width / 2, grip.y + grip.height / 2 + 40, { steps: 4 })
  await page.mouse.up()
  expect(Number(await separator.getAttribute('aria-valuenow'))).toBeLessThan(47)
  await panel.getByRole('button', { name: 'Collapse terminal panel' }).click()
  await expect(panel).toBeHidden()
  await expect(page.getByRole('button', { name: 'Logs', exact: true })).toBeFocused()
  await toggle.click()
  await page.getByRole('link', { name: 'Overview', exact: true }).click()
  await expect(panel.getByRole('log')).toContainText('status=200')
  await page.route('**/api/console?tail=250', (route) => route.fulfill({ json: {
    items: [{ source: 'other-service', available: true, logs: 'Other runtime ready' }],
  } }))
  await page.route('**/api/console/events?tail=500', (route) => route.fulfill({ contentType: 'text/event-stream', body: '' }))
  await panel.getByRole('button', { name: 'Runtime', exact: true }).click()
  await expect(panel.getByRole('log')).toContainText('Other runtime ready')
  await panel.getByRole('button', { name: 'Docked', exact: true }).click()
  await expect(panel.getByRole('log')).toContainText('status=200')
})

test('local k3s removal requires a reviewed confirmation', async ({ page }) => {
  await mockDashboard(page)
  await page.route('**/api/bootstrap', (route) => route.fulfill({ json: { ...bootstrap, local_k3s: true } }))
  await page.route('**/api/clusters', (route) => route.fulfill({ json: { items: [] } }))
  let removed = false
  await page.route('**/api/local-k3s', (route) => {
    if (route.request().method() === 'GET') {
      return route.fulfill({ json: removed ? { desired: 'removed', status: 'removed' } : { desired: 'running', status: 'ready' } })
    }
    expect(route.request().postDataJSON()).toEqual({ desired: 'removed', confirmation: 'remove local k3s' })
    removed = true
    return route.fulfill({ status: 202 })
  })
  await page.goto('/clusters')
  await page.getByRole('button', { name: 'Remove container' }).click()
  const dialog = page.getByRole('dialog', { name: 'Remove local k3s container' })
  await expect(dialog.getByText(/retains both data volumes/)).toBeVisible()
  const confirm = dialog.getByRole('button', { name: 'Remove local k3s container' })
  await expect(confirm).toBeDisabled()
  await dialog.getByRole('textbox', { name: 'Type the confirmation phrase' }).fill('remove local k3s')
  await confirm.click()
  await expect(page.getByRole('button', { name: 'Start local k3s' })).toBeVisible()
})

test('a GitHub App connection submits a named repository and shows its scope', async ({ page }) => {
  await mockDashboard(page)
  let connected = false
  await page.route('**/api/integrations', (route) => route.fulfill({ json: {
    github_device_enabled: true,
    items: connected ? [{
      id: 'github-app', kind: 'github', name: 'Studio', status: 'connected', github_app: true,
      config: { github_app: { owner: 'northstar', repository: 'studio' } },
    }] : [],
  } }))
  await page.route('**/api/integrations/github/app', (route) => {
    expect(route.request().postDataJSON()).toEqual({
      name: 'Studio', app_id: 123, installation_id: 456, owner: 'northstar',
      repository: 'studio', private_key: 'test-only-key',
    })
    connected = true
    return route.fulfill({ status: 201, json: { id: 'github-app' } })
  })
  await page.goto('/integrations')
  await page.getByRole('button', { name: 'Connect GitHub App' }).click()
  const dialog = page.getByRole('dialog', { name: 'Connect a GitHub App' })
  await expect(dialog.getByRole('button', { name: 'Connect installation' })).toBeDisabled()
  await dialog.getByLabel('Connection name').fill('Studio')
  await dialog.getByLabel('GitHub App ID').fill('123')
  await dialog.getByLabel('Installation ID').fill('456')
  await dialog.getByLabel('Repository owner').fill('northstar')
  await dialog.getByLabel('Repository name').fill('studio')
  await dialog.getByLabel('App private key').fill('test-only-key')
  await dialog.getByRole('button', { name: 'Connect installation' }).click()
  await expect(page.getByText('northstar/studio')).toBeVisible()
  await expect(page.getByText('test-only-key')).toHaveCount(0)
})
