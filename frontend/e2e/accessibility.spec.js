import { expect, test } from './fixtures'

const longReleaseRef = `refs/heads/feature/${'revision'.repeat(16)}`
const longClusterEndpoint = `https://${'cluster'.repeat(8)}.example.test:6443`
const longComponentName = 'worker'.repeat(8)

const routes = [
  ['/applications', 'heading', 'Traffic destinations'],
  ['/destinations', 'heading', 'This DEEPLOi host', 3],
  ['/clusters', 'heading', '12 of 12 pods are ready'],
  ['/topology', 'button', 'List'],
  ['/issues', 'heading', 'app.example.test needs an operator action'],
  ['/deployments', 'button', 'Inspect'],
  ['/settings', 'heading', 'Required release checks'],
  ['/projects/project-1', 'heading', 'Production'],
  ['/projects/project-1/releases/release-1', 'heading', 'Step timeline'],
]

test.beforeEach(async ({ page }) => {
  await page.route('**/api/events', (route) => route.fulfill({ contentType: 'text/event-stream', body: 'retry: 60000\n\n' }))
  await page.route('**/api/environments', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/bootstrap', (route) => route.fulfill({ json: { configured: true, product: 'DEEPLOi', version: '1.0.0', public_url: 'https://deploy.example.test', defaults: { host_address: '192.0.2.10', port_start: 22000, port_end: 22999 } } }))
  await page.route('**/api/auth/me', (route) => route.fulfill({ json: { user: { id: 'owner-1', username: 'owner', role: 'owner' }, csrf_token: 'test-csrf' } }))
  await page.route('**/api/diagnostics', (route) => route.fulfill({ json: {
    ready: true,
    release_ready: false,
    database: { available: true },
    worker: { available: true },
    dependencies: [{ name: 'docker', available: false, detail: 'Docker Engine is unavailable' }, { name: 'compose', available: true, version: '5.7.1' }, { name: 'git', available: true, version: '2.54.1' }],
    gates: [
      { id: 'control-plane', label: 'Control plane', ready: true, detail: 'Database migrated and worker healthy', required: true },
      { id: 'runtime', label: 'Docker runtime', ready: false, detail: 'Docker Engine, Compose, and Git are available', required: true },
      { id: 'recovery', label: 'Recovery snapshot', ready: false, detail: 'No database snapshot has been downloaded', required: false },
    ],
    public_url: 'https://deploy.example.test',
    host_address: '192.0.2.10',
    port_range: { start: 22000, end: 22999 },
    last_database_snapshot: null,
  } }))
  await page.route('**/api/deployments', (route) => route.fulfill({ json: { items: [{ id: 'deployment-1', project_name: 'Launchpad', environment_name: 'production', status: 'active', active: true, commit_sha: '0123456789abcdef', engine: 'docker', service_count: 2 }] } }))
  await page.route('**/api/docker-destinations', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/docker-capacity', (route) => route.fulfill({ json: { observed_at: new Date().toISOString(), items: [{ id: 'local', name: 'This DEEPLOi host', context_name: null, advertised_address: '192.0.2.10', status: 'connected', metrics: { available: true, summary: { container_count: 2, cpu_percent: 18.6, memory_used_bytes: 536_870_912, network_rx_bytes: 12_000_000, network_tx_bytes: 4_000_000, block_read_bytes: 8_000_000, block_write_bytes: 24_000_000, pids: 31 }, storage: [{ type: 'Images', size_bytes: 2_400_000_000 }], items: [{ name: 'launchpad-web', cpu_percent: 8.2, memory_percent: 28 }] } }] } }))
  await page.route('**/api/jobs', (route) => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/issues', (route) => route.fulfill({ json: { generated_at: new Date().toISOString(), score: 72, counts: { critical: 1, warning: 1, total: 2 }, items: [
    { id: 'release:one', severity: 'critical', kind: 'release', title: 'Launchpad release failed', summary: 'The candidate did not pass readiness.', context: 'Production environment', suggestion: 'Inspect the release timeline and runtime output before retrying.', status: 'failed', occurred_at: new Date().toISOString(), href: '/projects/project-1/releases/release-1' },
    { id: 'route:one', severity: 'warning', kind: 'route', title: 'app.example.test needs an operator action', summary: 'The protected route requires guided verification.', context: 'Launchpad', suggestion: 'Complete the protection step and verify it before promotion.', status: 'manual_action_required', occurred_at: new Date().toISOString(), href: '/routes?focus=route-1' },
  ] } }))
  await page.route('**/api/deployments/deployment-1/logs?**', (route) => route.fulfill({ json: { items: [{ source: 'launchpad-web', available: true, logs: 'INFO server ready on port 8080' }] } }))
  await page.route('**/api/deployments/deployment-1/logs/events?**', (route) => route.fulfill({ status: 200, contentType: 'text/event-stream', body: '' }))
  await page.route('**/api/projects', (route) => route.fulfill({ json: { items: [{ id: 'project-1', name: 'Launchpad', description: 'Customer application', status: 'active', environment_count: 2, updated_at: new Date().toISOString(), repository: { owner: 'northstar', name: 'launchpad' }, source_strategy: { kind: 'dockerfile' } }] } }))
  await page.route('**/api/projects/project-1', (route) => route.fulfill({ json: { id: 'project-1', name: 'Launchpad', slug: 'launchpad', status: 'active', repository: { provider: 'github', owner: 'northstar', name: 'launchpad', default_branch: 'main', private: true }, source_strategy: { kind: 'dockerfile' } } }))
  await page.route('**/api/projects/project-1/xray', (route) => route.fulfill({ json: {
    observed_at: new Date().toISOString(),
    summary: { health: 'healthy', healthy_resources: 4, attention_resources: 0, environments: 1, active_deployments: 0, services: 0, routes: 0, secret_bindings: 0, kubernetes_applications: 1 },
    nodes: [
      { id: 'repository:one', kind: 'Repository', name: 'northstar/launchpad', status: 'healthy', lane: 'source', detail: 'github · main', owner: 'Project source', metadata: { private: true } },
      { id: 'project:project-1', kind: 'Project', name: 'Launchpad', status: 'active', lane: 'source', detail: 'dockerfile source strategy', owner: 'DEEPLOi control plane', metadata: { slug: 'launchpad' } },
      { id: 'environment:one', kind: 'Environment', name: 'Production', status: 'configured', lane: 'delivery', detail: 'main → Edge k3s / launchpad-prod', owner: 'Project release policy', metadata: { runtime_engine: 'kubernetes' } },
      { id: 'kubernetes-application:one', kind: 'Kubernetes application', name: 'launchpad', status: 'ready', lane: 'runtime', detail: 'Edge k3s / launchpad-prod', owner: 'DEEPLOi server-side apply', metadata: { drift: 'clear' }, href: '/projects/project-1#kubernetes-runtime' },
    ],
    edges: [
      { id: 'repo-project', source: 'repository:one', target: 'project:project-1', relationship: 'sources' },
      { id: 'project-env', source: 'project:project-1', target: 'environment:one', relationship: 'owns' },
      { id: 'env-app', source: 'environment:one', target: 'kubernetes-application:one', relationship: 'runs as' },
    ],
    issues: [], timeline: [],
  } }))
  await page.route('**/api/projects/project-1/kubernetes', (route) => route.fulfill({ json: { observed_at: new Date().toISOString(), items: [{
    available: true,
    environment: { id: 'environment-1', name: 'Production' },
    cluster: { id: 'cluster-1', name: 'Edge k3s', status: 'connected', distribution: 'k3s' },
    namespace: 'launchpad-prod',
    application: { id: 'app-1', name: 'launchpad', status: 'ready', drift_state: { status: 'clear' } },
    runtime: {
      node_pool: { total: 3, ready: 3 },
      workloads: [{ kind: 'Deployment', name: 'launchpad-web', ready: 2, desired: 2, status: 'healthy' }],
      nodes: [{ name: 'edge-1', ready: true, pods: 6 }, { name: 'edge-2', ready: true, pods: 5 }],
      pods: [
        { name: 'launchpad-web-a', namespace: 'launchpad-prod', node: 'edge-1', phase: 'Running', ready: true, workload_kind: 'Deployment', workload: 'launchpad-web' },
        { name: 'launchpad-web-b', namespace: 'launchpad-prod', node: 'edge-2', phase: 'Running', ready: true, workload_kind: 'Deployment', workload: 'launchpad-web' },
      ],
      issues: [],
    },
  }] } }))
  await page.route('**/api/releases/release-1', (route) => route.fulfill({ json: {
    release: { id: 'release-1', commit_sha: '0123456789abcdef0123456789abcdef01234567', ref_name: longReleaseRef, actor: 'owner', trigger_kind: 'manual', status: 'failed', error_category: 'build_failed', error_message: 'The production build exited with status 1.', environment_name: 'Production', created_at: '2026-11-24T10:00:00Z', started_at: '2026-11-24T10:00:00Z', finished_at: '2026-11-24T10:00:13Z' },
    events: [{ id: 1, to_status: 'building', message: 'Building container image', created_at: '2026-11-24T10:00:04Z' }, { id: 2, to_status: 'failed', message: 'Build command failed', created_at: '2026-11-24T10:00:13Z' }],
    jobs: [{ id: 'job-1', job_type: 'release.pipeline', status: 'failed', attempts: 1, max_attempts: 3 }],
    job_events: [{ id: 1, stage: 'build', level: 'error', event_type: 'process_output', message: 'npm ERR! TypeScript compilation failed', metadata: { program: 'npm', stream: 'stderr', exit_code: 1 }, created_at: '2026-11-24T10:00:12Z' }],
    pipeline: { status: 'failed', active_stage: 'build', stages: [
      { id: 'source', label: 'Source', state: 'succeeded', duration_ms: 2000, attempt: 1, max_attempts: 3 },
      { id: 'validate', label: 'Validate', state: 'succeeded', duration_ms: 1000, attempt: 1, max_attempts: 3 },
      { id: 'build', label: 'Build', state: 'failed', duration_ms: 9000, attempt: 1, max_attempts: 3, failure: { category: 'build_failed', message: 'The production build exited with status 1.' }, next_action: 'Correct this stage failure, then create a release for the corrected immutable revision.' },
      { id: 'stage', label: 'Stage', state: 'skipped', duration_ms: null, attempt: 1, max_attempts: 3 },
      { id: 'verify', label: 'Verify', state: 'skipped', duration_ms: null, attempt: 1, max_attempts: 3 },
      { id: 'promote', label: 'Promote', state: 'skipped', duration_ms: null, attempt: 0, max_attempts: 0 },
    ] },
  } }))
  await page.route('**/api/routes', (route) => route.fulfill({ json: { items: [{ id: 'route-1', domain: 'app.example.test', path: '/', tls_mode: 'managed', protection_mode: 'public', project_name: 'Launchpad', status: 'active' }] } }))
  await page.route('**/api/traffic', (route) => route.fulfill({ json: { in_flight: 0, total_requests: 20, recent: [{ id: 'one', duration_ms: 4.2 }, { id: 'two', duration_ms: 5.4 }] } }))
  await page.route('**/api/clusters', (route) => route.fulfill({ json: { items: [{ id: 'cluster-1', name: 'Edge k3s', provider: 'k3s', status: 'connected', server_url: longClusterEndpoint, kubernetes_version: 'v1.32.3+k3s1', node_count: 3, default_namespace: 'deplj-system', last_checked_at: new Date().toISOString() }] } }))
  await page.route('**/api/clusters/cluster-1/overview?**', (route) => route.fulfill({ json: {
    observed_at: new Date().toISOString(),
    summary: { nodes: { total: 3, ready: 3 }, pods: { total: 12, ready: 12, warning: 0 }, deployments: { total: 4, ready: 4 }, statefulsets: 1, daemonsets: 1, services: 5, jobs: 2 },
    capacity: { metrics_available: true, cpu_percent: 32, memory_percent: 48 },
    namespaces: [{ name: 'launchpad-prod', workloads: 3, services: 2, pods: 6 }],
    workloads: [{ kind: 'Deployment', name: 'launchpad-web', namespace: 'launchpad-prod', ready: 2, desired: 2, status: 'healthy' }],
    pods: [{ name: 'launchpad-web-a', namespace: 'launchpad-prod', node: 'edge-1', phase: 'Running', ready: true, workload_kind: 'Deployment', workload: 'launchpad-web' }],
    issues: [],
    topology: {
      counts: { Ingress: 1, Service: 1, Deployment: 1, Pod: 1 },
      nodes: [
        { id: 'launchpad-prod/Ingress/app', kind: 'Ingress', name: 'app.example.test', namespace: 'launchpad-prod', status: 'healthy', detail: 'TLS · 1 path', lane: 'entry' },
        { id: 'launchpad-prod/Service/web', kind: 'Service', name: 'web', namespace: 'launchpad-prod', status: 'healthy', detail: 'ClusterIP :80', lane: 'network' },
        { id: 'launchpad-prod/Deployment/web', kind: 'Deployment', name: 'web', namespace: 'launchpad-prod', status: 'healthy', detail: '2/2 ready', lane: 'workload' },
        { id: 'launchpad-prod/Pod/web-abc', kind: 'Pod', name: 'web-abc', namespace: 'launchpad-prod', status: 'healthy', detail: 'Running', lane: 'runtime' },
      ],
      edges: [
        { id: 'e1', source: 'launchpad-prod/Ingress/app', target: 'launchpad-prod/Service/web', relationship: 'routes' },
        { id: 'e2', source: 'launchpad-prod/Service/web', target: 'launchpad-prod/Deployment/web', relationship: 'routes' },
        { id: 'e3', source: 'launchpad-prod/Deployment/web', target: 'launchpad-prod/Pod/web-abc', relationship: 'owns' },
      ],
    },
  } }))
  await page.route('**/api/clusters/cluster-1/applications', (route) => route.fulfill({ json: { items: [{ id: 'app-1', application: 'launchpad', namespace: 'launchpad-prod', manifest_hash: 'abc123def456', components: [{ name: 'web' }, { name: longComponentName }], migrations: ['launchpad-schema'], observed_state: { ready: true }, status: 'ready', applied_at: new Date().toISOString() }] } }))
})

for (const [route, role, name, level] of routes) {
  for (const theme of ['light', 'dark']) test(`${route} meets rendered contrast and target-size gates in ${theme} mode`, async ({ page }) => {
    await page.addInitScript((theme) => localStorage.setItem('deplj-theme', theme), theme)
    await page.emulateMedia({ reducedMotion: 'reduce' })
    await page.goto(route)
    await expect(page.locator('html')).toHaveAttribute('data-theme', theme)
    await expect(page.getByRole(role, { name, level, exact: true })).toBeVisible()

    const contrastFailures = await page.locator('body').evaluate((body) => {
      const channel = (value) => {
        const normalized = value / 255
        return normalized <= 0.03928 ? normalized / 12.92 : ((normalized + 0.055) / 1.055) ** 2.4
      }
      const luminance = ([red, green, blue]) => 0.2126 * channel(red) + 0.7152 * channel(green) + 0.0722 * channel(blue)
      const ratio = (first, second) => {
        const [high, low] = [luminance(first), luminance(second)].sort((a, b) => b - a)
        return (high + 0.05) / (low + 0.05)
      }
      const canvas = document.createElement('canvas')
      canvas.width = 1
      canvas.height = 1
      const context = canvas.getContext('2d', { willReadFrequently: true })
      const rgba = (value) => {
        if (!value || !context) return null
        context.clearRect(0, 0, 1, 1)
        context.fillStyle = value
        context.fillRect(0, 0, 1, 1)
        const [red, green, blue, alpha] = context.getImageData(0, 0, 1, 1).data
        return [red, green, blue, alpha / 255]
      }
      const background = (element) => {
        const stack = []
        let current = element
        while (current) {
          const color = rgba(getComputedStyle(current).backgroundColor)
          if (color && color[3] > 0) {
            stack.push(color)
            if (color[3] >= 1) break
          }
          current = current.parentElement
        }
        let result = [255, 255, 255]
        for (let index = stack.length - 1; index >= 0; index -= 1) {
          const [red, green, blue, alpha] = stack[index]
          result = [red * alpha + result[0] * (1 - alpha), green * alpha + result[1] * (1 - alpha), blue * alpha + result[2] * (1 - alpha)]
        }
        return result
      }

      return [...body.querySelectorAll('*')].flatMap((element) => {
        if (['SCRIPT', 'STYLE', 'SVG', 'PATH', 'USE'].includes(element.tagName)) return []
        if (element.matches(':disabled, [aria-disabled="true"]')) return []
        if (![...element.childNodes].some((node) => node.nodeType === Node.TEXT_NODE && node.textContent.trim())) return []
        const style = getComputedStyle(element)
        if (!element.getClientRects().length || style.visibility === 'hidden' || Number(style.opacity) === 0) return []
        const foreground = rgba(style.color)
        if (!foreground) return []
        const fontSize = Number.parseFloat(style.fontSize)
        const bold = Number.parseInt(style.fontWeight, 10) >= 700
        const required = fontSize >= 24 || (fontSize >= 18.66 && bold) ? 3 : 4.5
        const measured = ratio(foreground, background(element))
        return measured + 0.01 < required ? [{ text: element.textContent.trim().slice(0, 40), measured, required }] : []
      })
    })

    const smallTargets = await page.locator('a[href]:visible, button:visible, input:visible, textarea:visible, select:visible').evaluateAll((elements) => elements.flatMap((element) => {
      const rect = element.getBoundingClientRect()
      return rect.width < 24 || rect.height < 24 ? [{ label: element.textContent.trim() || element.getAttribute('aria-label') || element.tagName, width: rect.width, height: rect.height }] : []
    }))

    expect(contrastFailures).toEqual([])
    expect(smallTargets).toEqual([])
  })

  test(`${route} reflows without page-level horizontal scrolling`, async ({ page }) => {
    for (const width of [320, 414]) {
      await page.setViewportSize({ width, height: 800 })
      await page.goto(route)
      await expect(page.getByRole(role, { name, level, exact: true })).toBeVisible()
      const overflow = await page.locator('html').evaluate((element) => element.scrollWidth - element.clientWidth)
      expect(overflow, `${route} overflowed at ${width}px`).toBeLessThanOrEqual(1)
    }
  })
}

async function expectTextToFit(locator) {
  await expect(locator).toBeVisible()
  expect(await locator.evaluate((element) => {
    const range = document.createRange()
    range.selectNodeContents(element)
    const rightEdge = Math.min(element.parentElement.getBoundingClientRect().right, window.innerWidth)
    return [...range.getClientRects()].every((rect) => rect.right <= rightEdge + 1)
  })).toBe(true)
}

test('release identity shows a long branch reference within the card on mobile', async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 900 })
  await page.goto('/projects/project-1/releases/release-1')
  await expectTextToFit(page.getByText(longReleaseRef, { exact: true }))
})

test('Kubernetes connection details and component names fit a narrow screen', async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 900 })
  await page.goto('/clusters')
  await page.getByText('Connection details', { exact: true }).click()
  await expectTextToFit(page.getByText(longClusterEndpoint, { exact: true }))
  await expectTextToFit(page.getByText(longComponentName, { exact: true }))
  const inspect = page.getByRole('button', { name: 'Inspect logs' }).first()
  await expect(inspect).toBeVisible()
  expect(await page.locator('#main-content').evaluate((element) => element.scrollWidth - element.clientWidth)).toBeLessThanOrEqual(1)
  await inspect.focus()
  await expect(inspect).toBeInViewport({ ratio: 1 })

})

test('deployment terminal is keyboard operable and restores focus', async ({ page }) => {
  await page.goto('/deployments')
  const trigger = page.getByRole('button', { name: 'Logs' }).first()
  await trigger.focus()
  await trigger.press('Enter')

  const panel = page.getByRole('region', { name: 'Terminal panel' })
  await expect(panel).toBeFocused()
  await expect(panel.getByRole('log')).toBeVisible()
  await expect(panel.getByRole('status')).toHaveText(/live|connecting|reconnecting/i)

  await page.keyboard.press('Escape')
  await expect(panel).toBeHidden()
  await expect(trigger).toBeFocused()
})

test('skip link reaches the main content', async ({ page }) => {
  await page.goto('/clusters')
  const skipLink = page.getByRole('link', { name: 'Skip to main content' })
  await skipLink.focus()
  await expect(skipLink).toBeFocused()
  await skipLink.press('Enter')
  await expect(page.locator('#main-content')).toBeFocused()
})

for (const theme of ['light', 'dark']) test(`Kubernetes connection keeps the title and actions visible in ${theme} mode`, async ({ page }) => {
  await page.addInitScript((theme) => localStorage.setItem('deplj-theme', theme), theme)
  await page.setViewportSize(theme === 'light' ? { width: 320, height: 480 } : { width: 1280, height: 560 })
  await page.goto('/clusters')
  const trigger = page.getByRole('button', { name: 'Connect cluster', exact: true })
  await trigger.click()
  const modal = page.getByRole('dialog', { name: 'Connect a Kubernetes control plane' })
  const title = modal.getByRole('heading', { name: 'Connect a Kubernetes control plane' })
  const action = modal.getByRole('button', { name: 'Validate and connect' })
  await expect(title).toBeInViewport({ ratio: 1 })
  await expect(action).toBeInViewport({ ratio: 1 })
  expect(await title.evaluate((heading) => {
    const { x, y, width, height } = heading.getBoundingClientRect()
    return heading.contains(document.elementFromPoint(x + width / 2, y + height / 2))
  })).toBe(true)
  await modal.getByRole('radio', { name: 'Connect k3s' }).focus()
  await page.keyboard.press('ArrowRight')
  await expect(modal.getByRole('radio', { name: 'Existing cluster' })).toBeChecked()
  await page.keyboard.press('ArrowLeft')
  await expect(modal.getByRole('radio', { name: 'Connect k3s' })).toBeChecked()
  await expect(modal.getByRole('button', { name: 'Copy Download the installer' })).toBeHidden()
  await modal.getByText('Need to install k3s first?').click()
  await expect(modal.getByRole('button', { name: 'Copy Download the installer' })).toBeVisible()

  const kubeconfig = modal.locator('textarea').and(modal.getByRole('textbox', { name: /^Kubeconfig/ }))
  await kubeconfig.scrollIntoViewIfNeeded()
  await kubeconfig.pressSequentially('fixture')
  await expect(kubeconfig).toHaveValue('fixture')
  await expect(kubeconfig).toBeFocused()
  await expect(title).toBeInViewport({ ratio: 1 })
  await expect(action).toBeInViewport({ ratio: 1 })

  await page.keyboard.press('Control+k')
  await expect(modal).toBeVisible()
  await expect(page.getByRole('dialog', { name: 'Command center' })).toHaveCount(0)
  await page.keyboard.press('Escape')
  await expect(modal).toBeHidden()
  await expect(trigger).toBeFocused()
})

test('mobile theme persists and the navigation restores focus on Escape', async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 800 })
  await page.goto('/clusters')
  const light = page.getByRole('button', { name: 'Use light theme' })
  await light.click()
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'light')
  await page.reload()
  const dark = page.getByRole('button', { name: 'Use dark theme' })
  await expect(dark).toBeVisible()

  const nav = page.locator('#primary-navigation')
  const open = page.getByRole('button', { name: 'Open navigation' })
  const close = nav.getByRole('button', { name: 'Close navigation' })
  await expect(nav).toBeHidden()
  await open.press('Enter')
  await expect(close).toBeFocused()
  const lightBackground = await nav.evaluate((element) => getComputedStyle(element).backgroundColor)
  await page.keyboard.press('Escape')
  await expect(nav).toBeHidden()
  await expect(open).toBeFocused()

  await dark.click()
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark')
  await open.click()
  expect(await nav.evaluate((element) => getComputedStyle(element).backgroundColor)).not.toBe(lightBackground)
})
