import { chromium } from '@playwright/test'

const required = [
  'DEPLJ_ACCEPTANCE_BASE_URL',
  'DEPLJ_ACCEPTANCE_CONTEXT',
  'DEPLJ_ACCEPTANCE_USERNAME',
  'DEPLJ_ACCEPTANCE_PASSWORD',
  'DEPLJ_ACCEPTANCE_IMAGE_2',
  'DEPLJ_ACCEPTANCE_IMAGE_3',
  'DEPLJ_ACCEPTANCE_IMAGE_4',
]
for (const name of required) {
  if (!process.env[name]) throw new Error(`${name} is required`)
}

const baseURL = process.env.DEPLJ_ACCEPTANCE_BASE_URL.replace(/\/$/, '')
const images = [
  process.env.DEPLJ_ACCEPTANCE_IMAGE_2,
  process.env.DEPLJ_ACCEPTANCE_IMAGE_3,
  process.env.DEPLJ_ACCEPTANCE_IMAGE_4,
]
for (const image of images) {
  if (!/@sha256:[a-f0-9]{64}$/i.test(image)) throw new Error(`image is not digest-pinned: ${image}`)
}

const browser = await chromium.launch()
const page = await browser.newPage({ baseURL })

async function api(path, { method = 'GET', body, csrf } = {}) {
  return page.evaluate(async ({ path, method, body, csrf }) => {
    const response = await fetch(`/api${path}`, {
      method,
      credentials: 'same-origin',
      headers: {
        ...(body ? { 'content-type': 'application/json' } : {}),
        ...(csrf ? { 'x-csrf-token': csrf } : {}),
      },
      body: body ? JSON.stringify(body) : undefined,
    })
    const payload = await response.json().catch(() => ({}))
    if (!response.ok) throw new Error(`${method} ${path}: ${payload.error?.message || response.status}`)
    return payload
  }, { path, method, body, csrf })
}

async function waitForRelease(id, expected, timeout = 180_000) {
  const deadline = Date.now() + timeout
  let detail
  while (Date.now() < deadline) {
    detail = await api(`/releases/${id}`)
    if (expected.includes(detail.release?.status)) return detail
    if (['failed', 'canceled'].includes(detail.release?.status)) break
    await page.waitForTimeout(1_000)
  }
  const lastEvent = [...(detail?.job_events || []), ...(detail?.events || [])].at(-1)
  throw new Error(`release ${id} ended in ${detail?.release?.status || 'timeout'}: ${lastEvent?.message || 'no event'}`)
}

async function waitForJob(id, expected, timeout = 180_000) {
  const deadline = Date.now() + timeout
  let job
  while (Date.now() < deadline) {
    const jobs = await api('/jobs')
    job = jobs.items.find((item) => item.id === id)
    if (job && expected.includes(job.status)) return job
    if (job && ['failed', 'canceled'].includes(job.status)) break
    await page.waitForTimeout(1_000)
  }
  throw new Error(`job ${id} ended in ${job?.status || 'timeout'}: ${job?.error_message || 'no error'}`)
}

async function waitForDeploymentStates(assertion, timeout = 60_000) {
  const deadline = Date.now() + timeout
  let deployments
  while (Date.now() < deadline) {
    deployments = await api('/deployments')
    if (assertion(deployments.items)) return deployments.items
    await page.waitForTimeout(1_000)
  }
  throw new Error(`deployment states did not settle before timeout: ${JSON.stringify(deployments?.items || [])}`)
}

function projectBody(project, image) {
  return {
    name: project.name,
    slug: project.slug,
    description: project.description || '',
    repository: {
      provider: 'oci',
      owner: 'registry',
      name: image.split('@sha256:')[0],
      clone_url: `oci://${image}`,
      default_branch: 'digest',
      private: false,
    },
    source_strategy: { kind: 'image', image, runtime_port: 8080 },
  }
}

function environmentBody(environment, healthPath = '/health', readinessTimeout = 30) {
  return {
    name: environment.name,
    slug: environment.slug,
    branch_pattern: environment.branch_pattern,
    trigger_mode: environment.trigger_mode,
    auto_deploy: true,
    approval_required: false,
    preview_policy: environment.preview_policy,
    health_path: healthPath,
    readiness_timeout_seconds: readinessTimeout,
    retention_count: 2,
    resource_limits: environment.resource_limits,
    docker_destination_id: environment.docker_destination_id,
  }
}

async function createRelease(projectId, environmentId, image, csrf, label) {
  return api(`/projects/${projectId}/releases`, {
    method: 'POST',
    csrf,
    body: {
      environment_id: environmentId,
      commit_sha: image.split('@sha256:')[1],
      ref_name: label,
      actor: 'acceptance',
      trigger_kind: 'manual',
    },
  })
}

try {
  await page.goto('/login')
  await page.getByLabel('Username').fill(process.env.DEPLJ_ACCEPTANCE_USERNAME)
  await page.getByLabel('Password').fill(process.env.DEPLJ_ACCEPTANCE_PASSWORD)
  await page.getByRole('button', { name: 'Sign in' }).click()
  await page.getByRole('heading', { name: 'Know what is running before you change it.' }).waitFor()

  const session = await api('/auth/me')
  const csrf = session.csrf_token
  const projects = await api('/projects')
  const summary = projects.items.find((item) => item.slug === 'remote-destination-fixture')
  if (!summary) throw new Error('remote destination fixture project is missing')
  let project = await api(`/projects/${summary.id}`)
  const environments = await api(`/projects/${project.id}/environments`)
  const environment = environments.items.find((item) => item.slug === 'production')
  if (!environment) throw new Error('remote destination fixture environment is missing')
  if (environment.docker_destination_name !== 'Acceptance loopback') throw new Error('environment moved away from the remote destination')
  await api(`/environments/${environment.id}`, { method: 'PUT', csrf, body: environmentBody(environment) })

  const initialReleases = await api(`/projects/${project.id}/releases`)
  const first = initialReleases.items.find((item) => item.status === 'active')
  if (!first) throw new Error('initial active release is missing')

  await api(`/projects/${project.id}`, { method: 'PUT', csrf, body: projectBody(project, images[0]) })
  project = await api(`/projects/${project.id}`)
  const second = await createRelease(project.id, environment.id, images[0], csrf, 'lifecycle-2')
  await waitForRelease(second.id, ['active'])

  const rollback = await api(`/releases/${first.id}/rollback`, { method: 'POST', csrf })
  await waitForJob(rollback.job_id, ['succeeded'])
  await waitForRelease(first.id, ['active'])

  await api(`/projects/${project.id}`, { method: 'PUT', csrf, body: projectBody(project, images[1]) })
  project = await api(`/projects/${project.id}`)
  const third = await createRelease(project.id, environment.id, images[1], csrf, 'lifecycle-3')
  await waitForRelease(third.id, ['active'])

  await waitForDeploymentStates((items) => {
    const oldest = items.find((item) => item.release_id === first.id)
    const retained = items.find((item) => item.release_id === second.id)
    const active = items.find((item) => item.release_id === third.id)
    return oldest?.status === 'pruned'
      && retained?.status === 'retired'
      && active?.active
      && active.status === 'active'
  })
  await api(`/projects/${project.id}`, { method: 'PUT', csrf, body: projectBody(project, images[2]) })
  project = await api(`/projects/${project.id}`)
  await api(`/environments/${environment.id}`, { method: 'PUT', csrf, body: environmentBody(environment, '/not-ready') })
  const canceled = await createRelease(project.id, environment.id, images[2], csrf, 'lifecycle-cancel-running')
  await waitForRelease(canceled.id, ['verifying'])

  await api(`/projects/${project.id}`, { method: 'PUT', csrf, body: projectBody(project, images[0]) })
  project = await api(`/projects/${project.id}`)
  const queued = await createRelease(project.id, environment.id, images[0], csrf, 'lifecycle-cancel-queued')
  await waitForJob(queued.job_id, ['queued'])
  await api(`/jobs/${queued.job_id}/cancel`, { method: 'POST', csrf })
  await api(`/jobs/${canceled.job_id}/cancel`, { method: 'POST', csrf })
  await Promise.all([
    waitForJob(canceled.job_id, ['canceled']),
    waitForJob(queued.job_id, ['canceled']),
  ])
  const [canceledDetail, queuedDetail] = await Promise.all([
    waitForRelease(canceled.id, ['canceled']),
    waitForRelease(queued.id, ['canceled']),
  ])
  const afterCancel = await api('/deployments')
  const canceledDeployment = afterCancel.items.find((item) => item.release_id === canceled.id)
  if (canceledDeployment?.status !== 'canceled' || canceledDeployment.active) {
    throw new Error(`canceled candidate cleanup is inconsistent: ${canceledDeployment?.status || 'missing'}`)
  }
  const stillActive = afterCancel.items.find((item) => item.release_id === third.id)
  if (!stillActive?.active || stillActive.status !== 'active') throw new Error('canceling a candidate disturbed the active release')
  if (!canceledDetail.job_events.some((event) => event.event_type === 'candidate_cleanup')) throw new Error('cancel did not record candidate cleanup')
  if (afterCancel.items.some((item) => item.release_id === queued.id)) throw new Error('queued cancellation created runtime resources')
  if (!queuedDetail.events.some((event) => event.to_status === 'canceled')) throw new Error('queued release did not enter the canceled state')

  await api(`/projects/${project.id}`, { method: 'PUT', csrf, body: projectBody(project, images[1]) })
  project = await api(`/projects/${project.id}`)
  await api(`/environments/${environment.id}`, { method: 'PUT', csrf, body: environmentBody(environment, '/not-ready', 2) })
  const failed = await createRelease(project.id, environment.id, images[1], csrf, 'lifecycle-readiness-failure')
  const failedDetail = await waitForRelease(failed.id, ['failed'])
  await waitForJob(failed.job_id, ['failed'])
  const afterFailure = await api('/deployments')
  const failedDeployment = afterFailure.items.find((item) => item.release_id === failed.id)
  if (failedDeployment?.status !== 'failed' || failedDeployment.active) throw new Error('failed readiness candidate did not terminate cleanly')
  if (!failedDetail.job_events.some((event) => event.event_type === 'candidate_cleanup')) throw new Error('failed readiness did not record candidate cleanup')
  const failedDeploymentDetail = await api(`/deployments/${failedDeployment.id}`)
  const releasedPort = failedDeploymentDetail.services.find((service) => service.name === 'app')?.host_port
  if (!releasedPort) throw new Error('failed readiness candidate has no recorded host port')

  await api(`/projects/${project.id}`, { method: 'PUT', csrf, body: projectBody(project, images[2]) })
  project = await api(`/projects/${project.id}`)
  await api(`/environments/${environment.id}`, { method: 'PUT', csrf, body: environmentBody(environment) })
  const recovered = await createRelease(project.id, environment.id, images[2], csrf, 'lifecycle-port-reuse')
  await waitForRelease(recovered.id, ['active'])
  const afterRecovery = await api('/deployments')
  const recoveredDeployment = afterRecovery.items.find((item) => item.release_id === recovered.id)
  if (!recoveredDeployment?.active) throw new Error('healthy recovery release is not active')
  const recoveredDetail = await api(`/deployments/${recoveredDeployment.id}`)
  const reusedPort = recoveredDetail.services.find((service) => service.name === 'app')?.host_port
  if (reusedPort !== releasedPort) throw new Error(`failed candidate port was not reused: ${releasedPort} -> ${reusedPort}`)

  const cleanup = await api(`/projects/${project.id}`, { method: 'DELETE', csrf })
  await waitForJob(cleanup.job_id, ['succeeded'])
  const remainingProjects = await api('/projects')
  const remainingDeployments = await api('/deployments')
  if (remainingProjects.items.some((item) => item.id === project.id)) throw new Error('project still exists after cleanup')
  if (remainingDeployments.items.some((item) => item.project_id === project.id)) throw new Error('project deployments still exist after cleanup')

  console.log(JSON.stringify({
    rollback: { release_id: first.id, job_id: rollback.job_id, status: 'succeeded' },
    retention: { pruned: first.id, retained: second.id, active: third.id },
    cancellation: {
      running: { release_id: canceled.id, job_id: canceled.job_id, status: 'canceled', cleanup: true },
      queued: { release_id: queued.id, job_id: queued.job_id, status: 'canceled', runtime_created: false },
    },
    readiness_failure: { release_id: failed.id, status: 'failed', released_port: releasedPort, reused_by: recovered.id },
    project_cleanup: { project_id: project.id, job_id: cleanup.job_id, status: 'succeeded' },
    destination_context: process.env.DEPLJ_ACCEPTANCE_CONTEXT,
  }, null, 2))
} finally {
  await browser.close()
}
