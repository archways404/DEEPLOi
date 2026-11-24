import { chromium } from '@playwright/test'

const required = [
  'DEPLJ_ACCEPTANCE_BASE_URL',
  'DEPLJ_ACCEPTANCE_USERNAME',
  'DEPLJ_ACCEPTANCE_PASSWORD',
  'DEPLJ_ACCEPTANCE_IMAGE_4',
]
for (const name of required) {
  if (!process.env[name]) throw new Error(`${name} is required`)
}

const browser = await chromium.launch()
const page = await browser.newPage({ baseURL: process.env.DEPLJ_ACCEPTANCE_BASE_URL })

async function api(path, { method = 'GET', body, csrf } = {}) {
  return page.evaluate(async ({ path, method, body, csrf }) => {
    const response = await fetch(`/api${path}`, {
      method,
      credentials: 'same-origin',
      headers: { ...(body ? { 'content-type': 'application/json' } : {}), ...(csrf ? { 'x-csrf-token': csrf } : {}) },
      body: body ? JSON.stringify(body) : undefined,
    })
    const payload = await response.json().catch(() => ({}))
    if (!response.ok) throw new Error(`${method} ${path}: ${payload.error?.message || response.status}`)
    return payload
  }, { path, method, body, csrf })
}

try {
  await page.goto('/login')
  await page.getByLabel('Username').fill(process.env.DEPLJ_ACCEPTANCE_USERNAME)
  await page.getByLabel('Password').fill(process.env.DEPLJ_ACCEPTANCE_PASSWORD)
  await page.getByRole('button', { name: 'Sign in' }).click()
  await page.getByRole('heading', { name: 'Know what is running before you change it.' }).waitFor()
  const csrf = (await api('/auth/me')).csrf_token
  const projects = await api('/projects')
  const project = await api(`/projects/${projects.items.find((item) => item.slug === 'remote-destination-fixture').id}`)
  const environment = (await api(`/projects/${project.id}/environments`)).items.find((item) => item.slug === 'production')
  const image = process.env.DEPLJ_ACCEPTANCE_IMAGE_4
  await api(`/projects/${project.id}`, {
    method: 'PUT', csrf, body: {
      name: project.name, slug: project.slug, description: project.description || '',
      repository: { provider: 'oci', owner: 'registry', name: image.split('@sha256:')[0], clone_url: `oci://${image}`, default_branch: 'digest', private: false },
      source_strategy: { kind: 'image', image, runtime_port: 8080 },
    },
  })
  await api(`/environments/${environment.id}`, {
    method: 'PUT', csrf, body: {
      name: environment.name, slug: environment.slug, branch_pattern: environment.branch_pattern,
      trigger_mode: environment.trigger_mode, auto_deploy: true, approval_required: false,
      preview_policy: environment.preview_policy, health_path: '/not-ready', readiness_timeout_seconds: 120,
      retention_count: 2, resource_limits: environment.resource_limits, docker_destination_id: environment.docker_destination_id,
    },
  })
  const release = await api(`/projects/${project.id}/releases`, {
    method: 'POST', csrf, body: {
      environment_id: environment.id, commit_sha: image.split('@sha256:')[1],
      ref_name: 'leased-restart', actor: 'acceptance', trigger_kind: 'manual',
    },
  })
  const deadline = Date.now() + 120_000
  let detail
  while (Date.now() < deadline) {
    detail = await api(`/releases/${release.id}`)
    if (detail.release?.status === 'verifying') break
    if (['failed', 'canceled'].includes(detail.release?.status)) throw new Error(`leased restart candidate ended in ${detail.release.status}`)
    await page.waitForTimeout(1_000)
  }
  if (detail?.release?.status !== 'verifying') throw new Error('leased restart candidate did not enter verification')
  const deployment = (await api('/deployments')).items.find((item) => item.release_id === release.id)
  if (!deployment) throw new Error('leased restart candidate deployment is missing')
  console.log(JSON.stringify({ release_id: release.id, job_id: release.job_id, runtime_name: deployment.runtime_name }))
} finally {
  await browser.close()
}
