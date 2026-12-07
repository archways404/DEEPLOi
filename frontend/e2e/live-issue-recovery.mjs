import assert from 'node:assert/strict'
import { mkdir } from 'node:fs/promises'
import { resolve } from 'node:path'
import { chromium } from '@playwright/test'

const baseURL = (process.env.DEPLJ_ACCEPTANCE_BASE_URL || 'http://127.0.0.1:8085').replace(/\/$/, '')
const outputDir = resolve('test-results/live-issue-recovery')
await mkdir(outputDir, { recursive: true })

const browser = await chromium.launch()
const page = await browser.newPage({ baseURL, viewport: { width: 1440, height: 1000 } })
page.setDefaultTimeout(10_000)
await page.emulateMedia({ reducedMotion: 'reduce' })

async function openIssue(filter, title) {
  await page.goto('/issues')
  await page.getByRole('heading', { name: 'Issues that need a decision' }).waitFor()
  await page.getByRole('button', { name: filter }).click()
  const issue = page.getByRole('link', { name: new RegExp(title) })
  await issue.waitFor()
  const href = await issue.getAttribute('href')
  await issue.click()
  return href
}

try {
  await page.goto('/issues')
  await page.getByRole('heading', { name: 'Issues that need a decision' }).waitFor()
  const response = await page.request.get(`${baseURL}/api/issues`)
  assert.equal(response.ok(), true)
  const model = await response.json()
  const kinds = new Set(model.items.map((item) => item.kind))
  assert.deepEqual([...kinds].sort(), ['cluster', 'job', 'release', 'route', 'runtime'])
  const firstWarning = model.items.findIndex((item) => item.severity === 'warning')
  assert.ok(firstWarning > 0, 'critical issues must rank before warnings')
  assert.ok(model.items.slice(0, firstWarning).every((item) => item.severity === 'critical'))

  console.log('checking release recovery')
  const releaseHref = await openIssue('Releases', 'Launchpad release failed')
  assert.equal(releaseHref, '/projects/demo-project-web/releases/demo-release-failed')
  await page.getByRole('heading', { name: 'Step timeline' }).waitFor()
  await page.getByText('Readiness verification failed').waitFor()
  const failedReleaseResponse = await page.request.get(`${baseURL}/api/releases/demo-release-failed`)
  assert.equal(failedReleaseResponse.ok(), true)
  const failedRelease = await failedReleaseResponse.json()
  assert.equal(failedRelease.pipeline.active_stage, 'verify')
  assert.deepEqual(failedRelease.pipeline.stages.map((stage) => stage.state), ['succeeded', 'succeeded', 'succeeded', 'succeeded', 'failed', 'skipped'])
  assert.equal(failedRelease.job_events.some((event) => event.stage === 'build' && event.message.includes('[REDACTED]')), true)
  assert.equal(failedRelease.job_events.some((event) => event.stage === 'verify' && event.metadata.exit_code === 22), true)
  const verifyStage = page.getByRole('button', { name: /Verify, failed/ })
  await verifyStage.focus()
  await page.keyboard.press('Enter')
  const failedTerminal = page.getByRole('region', { name: 'release.f8a33d94.verify live terminal' })
  await failedTerminal.waitFor()
  assert.match(await failedTerminal.getByRole('log').textContent(), /GET \/health status=503/)
  assert.match(await failedTerminal.getByRole('status').textContent(), /polling/i)

  console.log('checking successful release execution')
  await page.goto('/projects/demo-project-homelab/releases/demo-release-homelab')
  await page.getByRole('heading', { name: 'Step timeline' }).waitFor()
  const successfulReleaseResponse = await page.request.get(`${baseURL}/api/releases/demo-release-homelab`)
  assert.equal(successfulReleaseResponse.ok(), true)
  const successfulRelease = await successfulReleaseResponse.json()
  assert.equal(successfulRelease.pipeline.status, 'active')
  assert.deepEqual(successfulRelease.pipeline.stages.map((stage) => stage.state), ['succeeded', 'succeeded', 'succeeded', 'succeeded', 'succeeded', 'succeeded'])
  const successfulTerminal = page.getByRole('region', { name: 'release.5cb58b5e.all live terminal' })
  await successfulTerminal.waitFor()
  const successfulOutput = await successfulTerminal.getByRole('log').textContent()
  assert.match(successfulOutput, /npm run build/)
  assert.match(successfulOutput, /GET \/health status=200/)
  await page.setViewportSize({ width: 320, height: 780 })
  await page.reload()
  await page.getByRole('heading', { name: 'Step timeline' }).waitFor()
  const releaseDimensions = await page.evaluate(() => ({ page: document.documentElement.scrollWidth, viewport: window.innerWidth }))
  assert.ok(releaseDimensions.page <= releaseDimensions.viewport, `Release execution overflows horizontally: ${JSON.stringify(releaseDimensions)}`)
  await page.setViewportSize({ width: 1440, height: 1000 })

  console.log('checking runtime recovery')
  const runtimeHref = await openIssue('Runtime', 'Launchpad/web is unhealthy')
  assert.equal(runtimeHref, '/deployments?focus=demo-deployment-failed')
  await page.getByRole('region', { name: 'Terminal panel' }).getByRole('log').waitFor()
  await page.getByText('demo-web-failed').waitFor()

  console.log('checking route recovery')
  const routeHref = await openIssue('Routes', 'preview.demo.internal/ is not reconciled')
  assert.equal(routeHref, '/routes?focus=demo-route-drifted')
  const focusedRoute = page.locator('#route-demo-route-drifted')
  await focusedRoute.waitFor()
  assert.equal(await focusedRoute.getAttribute('aria-current'), 'true')

  console.log('checking cluster recovery')
  const clusterHref = await openIssue('Clusters', 'Recovery k3s is not reachable')
  assert.equal(clusterHref, '/clusters?focus=demo-cluster-recovery')
  await page.getByRole('button', { name: /Cluster Recovery k3s/ }).waitFor()
  await page.getByRole('alert').waitFor()

  console.log('checking job recovery')
  const jobHref = await openIssue('Jobs', 'backup snapshot job exhausted its attempts')
  assert.equal(jobHref, '/activity?focus=demo-job-backup')
  const focusedJob = page.locator('#job-demo-job-backup')
  await focusedJob.waitFor()
  assert.equal(await focusedJob.getAttribute('aria-current'), 'true')
  await page.getByText('Snapshot destination is unavailable.').waitFor()

  await page.setViewportSize({ width: 320, height: 780 })
  await page.goto('/issues')
  await page.getByRole('heading', { name: 'Issues that need a decision' }).waitFor()
  await page.waitForTimeout(250)
  const dimensions = await page.evaluate(() => ({ page: document.documentElement.scrollWidth, viewport: window.innerWidth }))
  assert.ok(dimensions.page <= dimensions.viewport, `Issues overflows horizontally: ${JSON.stringify(dimensions)}`)
  await page.evaluate(() => { document.activeElement?.blur(); window.scrollTo(0, 0) })
  await page.screenshot({ path: resolve(outputDir, 'issues-mobile.png'), fullPage: true })

  console.log(JSON.stringify({
    baseURL,
    issueKinds: [...kinds].sort(),
    recoveryPaths: { releaseHref, runtimeHref, routeHref, clusterHref, jobHref },
    responsiveWidth: 320,
    screenshots: outputDir,
  }, null, 2))
} finally {
  await browser.close()
}
