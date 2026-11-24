import assert from 'node:assert/strict'
import { mkdir } from 'node:fs/promises'
import { resolve } from 'node:path'
import { chromium } from '@playwright/test'

const baseURL = (process.env.DEPLJ_ACCEPTANCE_BASE_URL || 'http://127.0.0.1:8084').replace(/\/$/, '')
const username = process.env.DEPLJ_ACCEPTANCE_USERNAME || 'acceptance-owner'
const password = process.env.DEPLJ_ACCEPTANCE_PASSWORD || 'acceptance-only correct horse battery staple'
const outputDir = resolve('test-results/live-kubernetes-ui')
await mkdir(outputDir, { recursive: true })

const browser = await chromium.launch()
const page = await browser.newPage({ baseURL, viewport: { width: 1536, height: 1024 } })

async function expectBodyFitsViewport(label) {
  const dimensions = await page.evaluate(() => ({
    documentWidth: document.documentElement.scrollWidth,
    viewportWidth: window.innerWidth,
  }))
  assert.ok(dimensions.documentWidth <= dimensions.viewportWidth, `${label} overflows horizontally: ${JSON.stringify(dimensions)}`)
}

async function chooseSelect(label, option) {
  await page.getByRole('button', { name: new RegExp(`^${label}`) }).click()
  await page.getByRole('option', { name: new RegExp(option) }).getByRole('button').click()
}

try {
  await page.goto('/login')
  await page.getByLabel('Username').fill(username)
  await page.getByLabel('Password').fill(password)
  await page.getByRole('button', { name: 'Sign in' }).click()
  await page.getByRole('heading', { name: 'Know what is running before you change it.' }).waitFor()

  await page.goto('/applications')
  await page.getByRole('heading', { name: 'One application. Any runtime.' }).waitFor()
  const applications = page.getByLabel('Applications')
  for (const workload of ['studio-api', 'studio-cache', 'studio-web', 'studio-worker']) {
    await applications.getByRole('button', { name: new RegExp(workload) }).waitFor()
  }
  await applications.getByRole('button', { name: /studio-worker/ }).click()
  await page.getByText('0 of 2 replicas are ready.').waitFor()
  await page.screenshot({ path: resolve(outputDir, 'applications-desktop.png'), fullPage: true })
  await page.getByRole('link', { name: 'Open application' }).click()

  await page.getByRole('heading', { name: 'Topology' }).waitFor()
  await page.getByRole('complementary', { name: 'studio-worker resource details' }).waitFor()
  assert.match(page.url(), /namespace=lab-studio/)
  assert.match(page.url(), /focus=lab-studio%2FDeployment%2Fstudio-worker/)

  await page.getByRole('button', { name: /Ingress studio/ }).waitFor()
  await page.getByRole('button', { name: /Service studio-web/ }).waitFor()
  await page.getByRole('button', { name: /Deployment studio-web/ }).waitFor()
  await page.getByRole('button', { name: /Pod studio-web/ }).first().waitFor()
  await page.getByRole('button', { name: /ConfigMap studio-runtime/ }).waitFor()
  await page.getByRole('button', { name: /PersistentVolumeClaim studio-data/ }).waitFor()

  await page.getByRole('button', { name: /Deployment studio-web/ }).click()
  const inspector = page.getByRole('complementary', { name: 'studio-web resource details' })
  await inspector.getByText('Direct relationships').waitFor()
  await inspector.getByText(/Service studio-web/).waitFor()
  await inspector.getByText(/Pod studio-web/).first().waitFor()
  await page.getByRole('button', { name: /ConfigMap studio-runtime/ }).click()
  await page.getByRole('complementary', { name: 'studio-runtime resource details' }).getByText(/Pod studio-web/).first().waitFor()
  await page.getByRole('button', { name: /PersistentVolumeClaim studio-data/ }).click()
  await page.getByRole('complementary', { name: 'studio-data resource details' }).getByText(/Pod studio-cache/).waitFor()

  const search = page.getByLabel('Search resources')
  await search.fill('studio-runtime')
  await page.getByRole('button', { name: /ConfigMap studio-runtime/ }).waitFor()
  assert.equal(await page.getByRole('button', { name: /Deployment studio-web/ }).count(), 0)
  await search.fill('')
  await page.getByRole('button', { name: /Config Maps/ }).click()
  await page.getByRole('button', { name: /ConfigMap studio-runtime/ }).waitFor()
  assert.equal(await page.getByRole('button', { name: /Service studio-web/ }).count(), 0)
  await page.getByRole('button', { name: /Show all/ }).click()

  await page.getByRole('button', { name: 'By namespace' }).click()
  await page.getByRole('button', { name: 'Zoom in' }).click()
  await page.getByText('110%').waitFor()
  await page.getByRole('button', { name: 'Reset zoom' }).click()
  await page.getByRole('button', { name: 'List' }).click()
  await page.getByRole('table').waitFor()
  await page.getByRole('button', { name: 'Inspect' }).first().focus()
  await page.keyboard.press('Enter')
  await page.locator('aside[aria-label$="resource details"]').waitFor()
  await page.getByRole('button', { name: 'Graph' }).click()
  await page.evaluate(() => { document.activeElement?.blur(); window.scrollTo(0, 0) })
  await page.screenshot({ path: resolve(outputDir, 'topology-desktop.png'), fullPage: true })

  await page.goto('/issues')
  await page.getByRole('heading', { name: 'Issues that need a decision' }).waitFor()
  await page.getByRole('button', { name: 'Clusters' }).click()
  const workerIssue = page.getByRole('link', { name: /Deployment studio-worker needs attention/ })
  await workerIssue.waitFor()
  await page.evaluate(() => { document.activeElement?.blur(); window.scrollTo(0, 0) })
  await page.screenshot({ path: resolve(outputDir, 'issues-desktop.png'), fullPage: true })
  await workerIssue.click()
  await page.getByRole('complementary', { name: 'studio-worker resource details' }).waitFor()

  await page.setViewportSize({ width: 320, height: 780 })
  await page.goto('/applications')
  await page.getByRole('heading', { name: 'One application. Any runtime.' }).waitFor()
  await applications.getByRole('button', { name: /studio-worker/ }).waitFor()
  await expectBodyFitsViewport('Applications at 320px')
  await page.screenshot({ path: resolve(outputDir, 'applications-mobile.png'), fullPage: true })

  await page.goto('/topology')
  await page.getByRole('heading', { name: 'Topology' }).waitFor()
  await chooseSelect('Namespace', 'lab-studio')
  await page.getByRole('button', { name: 'List' }).click()
  await page.getByRole('table').waitFor()
  await expectBodyFitsViewport('Topology at 320px')
  await page.evaluate(() => { document.activeElement?.blur(); window.scrollTo(0, 0) })
  await page.screenshot({ path: resolve(outputDir, 'topology-mobile.png'), fullPage: true })

  console.log(JSON.stringify({
    baseURL,
    applications: ['studio-api', 'studio-cache', 'studio-web', 'studio-worker'],
    topology: ['Ingress', 'Service', 'Deployment', 'Pod', 'ConfigMap', 'PersistentVolumeClaim'],
    issue: 'Deployment studio-worker needs attention',
    responsiveWidth: 320,
    screenshots: outputDir,
  }, null, 2))
} finally {
  await browser.close()
}
