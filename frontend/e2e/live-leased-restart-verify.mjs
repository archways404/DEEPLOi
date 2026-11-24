import { chromium } from '@playwright/test'

const required = [
  'DEPLJ_ACCEPTANCE_BASE_URL',
  'DEPLJ_ACCEPTANCE_USERNAME',
  'DEPLJ_ACCEPTANCE_PASSWORD',
  'DEPLJ_ACCEPTANCE_LEASED_RELEASE',
  'DEPLJ_ACCEPTANCE_LEASED_JOB',
]
for (const name of required) {
  if (!process.env[name]) throw new Error(`${name} is required`)
}

const browser = await chromium.launch()
const page = await browser.newPage({ baseURL: process.env.DEPLJ_ACCEPTANCE_BASE_URL })

async function api(path, { method = 'GET', csrf } = {}) {
  return page.evaluate(async ({ path, method, csrf }) => {
    const response = await fetch(`/api${path}`, { method, credentials: 'same-origin', headers: csrf ? { 'x-csrf-token': csrf } : {} })
    const payload = await response.json().catch(() => ({}))
    if (!response.ok) throw new Error(`${method} ${path}: ${payload.error?.message || response.status}`)
    return payload
  }, { path, method, csrf })
}

try {
  await page.goto('/login')
  await page.getByLabel('Username').fill(process.env.DEPLJ_ACCEPTANCE_USERNAME)
  await page.getByLabel('Password').fill(process.env.DEPLJ_ACCEPTANCE_PASSWORD)
  await page.getByRole('button', { name: 'Sign in' }).click()
  await page.getByRole('heading', { name: 'Know what is running before you change it.' }).waitFor()
  const csrf = (await api('/auth/me')).csrf_token
  const jobId = process.env.DEPLJ_ACCEPTANCE_LEASED_JOB
  const releaseId = process.env.DEPLJ_ACCEPTANCE_LEASED_RELEASE
  const deadline = Date.now() + 90_000
  let job
  while (Date.now() < deadline) {
    job = (await api('/jobs')).items.find((item) => item.id === jobId)
    if (job?.status === 'running' && job.attempts >= 2) break
    await page.waitForTimeout(1_000)
  }
  if (job?.status !== 'running' || job.attempts < 2) throw new Error(`leased job did not resume: ${JSON.stringify(job)}`)
  const deployments = (await api('/deployments')).items.filter((item) => item.release_id === releaseId)
  if (deployments.length !== 1 || deployments[0].status !== 'verifying') throw new Error(`leased restart duplicated or lost its deployment: ${JSON.stringify(deployments)}`)
  await api(`/jobs/${jobId}/cancel`, { method: 'POST', csrf })
  while (Date.now() < deadline) {
    job = (await api('/jobs')).items.find((item) => item.id === jobId)
    if (job?.status === 'canceled') break
    await page.waitForTimeout(1_000)
  }
  const release = await api(`/releases/${releaseId}`)
  const finalDeployments = (await api('/deployments')).items.filter((item) => item.release_id === releaseId)
  if (job?.status !== 'canceled' || release.release?.status !== 'canceled' || finalDeployments.length !== 1 || finalDeployments[0].status !== 'canceled') {
    throw new Error('resumed leased job did not cancel and clean up consistently')
  }
  console.log(JSON.stringify({ release_id: releaseId, job_id: jobId, attempts: job.attempts, deployment_count: finalDeployments.length, status: 'canceled' }, null, 2))
} finally {
  await browser.close()
}
