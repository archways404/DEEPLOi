import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { createHash, randomBytes } from 'node:crypto'
import { readFile } from 'node:fs/promises'
import { chromium, expect } from '@playwright/test'

const baseURL = new URL(process.env.DEPLJ_ACCEPTANCE_BASE_URL)
const project = process.env.DEPLJ_BUNDLED_ACCEPTANCE_PROJECT || ''
assert.equal(baseURL.hostname, '127.0.0.1')
assert.match(project, /^deplj-bundled-check-[a-z0-9]+$/)

const image = 'docker.io/nginxinc/nginx-unprivileged@sha256:b5047b9b76845eac124358373c6852377c52e4b05834a47647e955dd91cb8f1e'
const docker = (...args) => execFileSync('docker', args, { encoding: 'utf8', timeout: 20_000 }).trim()
function container(service) {
  const id = docker('ps', '-aq', '--filter', `label=com.docker.compose.project=${project}`, '--filter', `label=com.docker.compose.service=${service}`)
  assert.match(id, /^[a-f0-9]+$/, `Expected one disposable ${service} container`)
  return id
}
const engine = container('runtime-docker')
const cluster = container('runtime-k3s')
const plane = container('deplj')
docker('exec', plane, 'sh', '-ec', 'test ! -S /var/run/docker.sock')
const engineCli = (...args) => docker('exec', engine, 'docker', '-H', 'unix:///run/deplj-docker/docker.sock', ...args)
const clusterCli = (...args) => docker('exec', cluster, 'kubectl', '--kubeconfig=/run/deplj-k3s/kubeconfig', ...args)
const running = (id) => docker('inspect', '--format', '{{.State.Running}}', id)
const browser = await chromium.launch()

try {
  const context = await browser.newContext({ baseURL: baseURL.origin })
  const page = await context.newPage()
  const client = page.request
  const setup = await client.post('/api/setup', { data: {
    setup_token: (await readFile(process.env.DEPLJ_BUNDLED_ACCEPTANCE_TOKEN_FILE, 'utf8')).trim(),
    username: 'acceptance-owner',
    password: randomBytes(24).toString('hex'),
    public_url: baseURL.origin,
    host_address: '127.0.0.1',
  } })
  assert.ok(setup.ok())
  const headers = { 'x-csrf-token': (await setup.json()).csrf_token }
  await page.goto('/destinations')
  const panel = page.getByRole('region', { name: 'Bundled runtimes' })
  const diagnostics = async () => (await (await client.get('/api/diagnostics')).json()).dependencies
  await expect.poll(async () => (await diagnostics()).find(({ name }) => name === 'docker').available,
    { timeout: 60_000 }).toBe(true)

  await expect.poll(() => {
    try { return clusterCli('get', '--raw=/readyz') } catch { return '' }
  }, { timeout: 90_000 }).toBe('ok')
  await panel.getByRole('button', { name: 'Connect bundled k3s' }).click()
  await expect.poll(async () => {
    const { items } = await (await client.get('/api/clusters')).json()
    return items.find(({ id }) => id === 'bundled-local-k3s')?.status
  }, { timeout: 30_000 }).toBe('connected')

  engineCli('volume', 'create', 'deplj-bundled-check')
  engineCli('run', '-d', '--name', 'bundled-web', '--restart', 'unless-stopped', '-p', '22000:8080', image)
  const workload = async () => {
    try { return (await fetch('http://127.0.0.1:22000/', { signal: AbortSignal.timeout(1000) })).status } catch { return 0 }
  }
  await expect.poll(workload, { timeout: 20_000 }).toBe(200)
  clusterCli('create', 'namespace', 'deplj-bundled-check')
  await panel.getByRole('button', { name: 'Stop Local Docker Engine' }).click()
  await expect.poll(() => running(engine), { timeout: 50_000 }).toBe('false')
  assert.equal(running(cluster), 'true')
  assert.equal(running(plane), 'true')
  await expect.poll(workload, { timeout: 20_000 }).toBe(0)
  await panel.getByRole('button', { name: 'Start Local Docker Engine' }).click()
  await expect.poll(async () => (await diagnostics()).find(({ name }) => name === 'docker').available,
    { timeout: 60_000 }).toBe(true)
  assert.match(engineCli('volume', 'ls', '-q'), /deplj-bundled-check/)
  await expect.poll(workload, { timeout: 30_000 }).toBe(200)

  await panel.getByRole('button', { name: 'Stop Local k3s' }).click()
  await expect.poll(() => running(cluster), { timeout: 50_000 }).toBe('false')
  assert.equal(running(engine), 'true')
  assert.equal(running(plane), 'true')
  await panel.getByRole('button', { name: 'Start Local k3s' }).click()
  await expect.poll(() => {
    try { return clusterCli('get', 'namespace', 'deplj-bundled-check', '-o', 'name') } catch { return '' }
  }, { timeout: 90_000 }).toBe('namespace/deplj-bundled-check')
  console.log('Both shared runtimes started and stopped independently through the UI and kept their data.')

  async function createProject(name) {
    const response = await client.post('/api/project-groups', { headers, data: { name } })
    assert.equal(response.status(), 201, await response.text())
    return (await response.json()).id
  }
  async function startDedicatedCluster(group) {
    const projectPage = await context.newPage()
    await projectPage.goto(`/projects/groups/${group}`)
    const controls = projectPage.getByRole('region', { name: 'Dedicated k3s cluster' })
    await controls.getByRole('button', { name: 'Create k3s cluster' }).click()
    return { page: projectPage, controls, group, id: `project-k3s-${group}` }
  }
  const dedicatedContainer = (group) => docker('ps', '-aq', '--filter', `label=io.deplj.bundle=${project}`, '--filter', `label=io.deplj.project-k3s=${group}`)
  async function connectDedicatedCluster({ controls, group, id }) {
    const connect = controls.getByRole('button', { name: 'Connect cluster', exact: true })
    await expect(connect).toBeVisible({ timeout: 150_000 })
    await connect.click()
    await expect(controls.getByText('Connected. Choose this cluster', { exact: false })).toBeVisible({ timeout: 30_000 })
    const { items } = await (await client.get('/api/clusters')).json()
    assert.equal(items.find((item) => item.id === id)?.project_group_id, group)
    const container = dedicatedContainer(group)
    assert.match(container, /^[a-f0-9]+$/)
    assert.equal(docker('port', container), '')
    return container
  }

  const first = await startDedicatedCluster(await createProject('First project'))
  const second = await startDedicatedCluster(await createProject('Second project'))
  const [firstContainer, secondContainer] = await Promise.all([connectDedicatedCluster(first), connectDedicatedCluster(second)])
  const prepareNamespace = async (target, name) => {
    await target.controls.getByRole('button', { name: 'Prepare namespace' }).click()
    const dialog = target.page.getByRole('dialog', { name: 'Prepare a namespace' })
    await dialog.getByLabel('Namespace').fill(name)
    await dialog.getByRole('button', { name: 'Prepare namespace' }).click()
    return dialog
  }
  const rejectedNamespace = await prepareNamespace(first, 'kube-system')
  await expect(rejectedNamespace.getByText('Use a non-system namespace', { exact: false })).toBeVisible()
  await rejectedNamespace.getByRole('button', { name: 'Cancel' }).click()
  for (let attempt = 0; attempt < 2; attempt++) {
    const prepared = await prepareNamespace(first, 'guided-staging')
    await expect(prepared.getByRole('status')).toContainText('guided-staging is ready')
    await prepared.getByRole('button', { name: 'Done' }).click()
  }
  assert.equal(docker('exec', firstContainer, 'kubectl', 'get', 'namespace/guided-staging', '-o', 'name'), 'namespace/guided-staging')
  assert.equal(docker('exec', secondContainer, 'kubectl', 'get', 'namespace/guided-staging', '--ignore-not-found'), '')
  assert.notEqual(firstContainer, secondContainer)
  const kubectl = (container, ...args) => docker('exec', container, 'kubectl', ...args)
  const source = {
    name: 'Dedicated web',
    slug: 'dedicated-web',
    repository: { provider: 'github', owner: 'deplj-fixture', name: 'dedicated-web', clone_url: 'https://github.com/deplj-fixture/dedicated-web.git', default_branch: 'main' },
    initial_environment: { name: 'Production', slug: 'production', branch_pattern: 'main', runtime_engine: 'kubernetes', cluster_id: first.id, kubernetes_namespace: 'deplj-project' },
  }
  const rejected = await client.post('/api/projects', { headers, data: { ...source, group_id: second.group } })
  assert.equal(rejected.status(), 409, await rejected.text())
  assert.match(await rejected.text(), /dedicated to a different project/)
  const accepted = await client.post('/api/projects', { headers, data: { ...source, group_id: first.group } })
  assert.equal(accepted.status(), 201, await accepted.text())
  const { id: sourceId, initial_environment_id: environmentId } = await accepted.json()
  const move = await client.put(`/api/projects/${sourceId}/group`, { headers, data: { group_id: second.group } })
  assert.equal(move.status(), 409, await move.text())

  const application = {
    environment_id: environmentId,
    manifest: JSON.stringify({
      apiVersion: 'deplj.io/v1alpha1',
      kind: 'Application',
      metadata: { name: source.slug, namespace: 'deplj-project' },
      spec: { services: [{ name: 'app', image, ports: [{ name: 'http', containerPort: 8080 }] }] },
    }),
  }
  const plan = await client.post('/api/applications/plan', { headers, data: application })
  assert.ok(plan.ok(), await plan.text())
  const { manifest_hash: plan_hash } = await plan.json()
  const applyPath = `/api/clusters/${first.id}/applications/apply`
  const standalone = await client.post(applyPath, { headers, data: { manifest: application.manifest, plan_hash } })
  assert.equal(standalone.status(), 409, await standalone.text())
  const apply = await client.post(applyPath, { headers, data: { ...application, plan_hash } })
  assert.ok(apply.ok(), await apply.text())
  await expect.poll(async () => {
    const { items } = await (await client.get(`/api/clusters/${first.id}/applications`)).json()
    return items.find((item) => item.environment_id === environmentId)?.status
  }, { timeout: 120_000 }).toBe('ready')
  const deployment = `deployment.apps/${source.slug}-app`
  assert.equal(kubectl(firstContainer, 'get', deployment, '--namespace=deplj-project', '-o', 'name'), deployment)
  assert.equal(kubectl(secondContainer, 'get', deployment, '--namespace=deplj-project', '--ignore-not-found'), '')

  const applications = async () => {
    const response = await client.get(`/api/clusters/${first.id}/applications`)
    assert.ok(response.ok(), await response.text())
    return (await response.json()).items
  }
  const active = (await applications()).find((item) => item.environment_id === environmentId)
  const revisionsPath = `/api/clusters/${first.id}/applications/${active.id}/revisions`
  const baseline = (await (await client.get(revisionsPath)).json()).items[0]
  assert.equal(baseline.manifest_hash, plan_hash)
  const changedManifest = JSON.parse(application.manifest)
  changedManifest.spec.services[0].environment = { ROLLBACK_CHECK: 'newer' }
  const changed = { ...application, manifest: JSON.stringify(changedManifest) }
  const changedPlan = await client.post('/api/applications/plan', { headers, data: changed })
  assert.ok(changedPlan.ok(), await changedPlan.text())
  const updated = await client.post(applyPath, { headers, data: {
    ...changed, plan_hash: (await changedPlan.json()).manifest_hash,
  } })
  assert.ok(updated.ok(), await updated.text())
  const { job_id: updatedJob } = await updated.json()
  async function waitForRevision(job) {
    await expect.poll(async () => (await applications()).find((item) => item.job_id === job)?.status,
      { timeout: 120_000 }).toBe('ready')
  }
  await waitForRevision(updatedJob)
  const value = () => kubectl(firstContainer, 'get', deployment, '--namespace=deplj-project',
    '-o', 'jsonpath={.spec.template.spec.containers[0].env[?(@.name=="ROLLBACK_CHECK")].value}')
  assert.equal(value(), 'newer')
  await page.goto(`/clusters?focus=${encodeURIComponent(first.id)}`)
  await page.getByRole('button', { name: 'Release history' }).click()
  const history = page.getByRole('dialog', { name: 'Kubernetes release history' })
  await expect(history.getByText('This revision is already active')).toBeVisible()
  await history.getByRole('button', { name: 'Review rollback' }).click()
  const queuedRollback = page.waitForResponse((response) =>
    response.url().endsWith(`/revisions/${baseline.id}/rollback`) && response.request().method() === 'POST')
  await history.getByRole('button', { name: 'Reapply revision' }).click()
  const result = await queuedRollback
  assert.ok(result.ok(), await result.text())
  await waitForRevision((await result.json()).job_id)
  assert.equal(value(), '')
  assert.equal((await applications()).find((item) => item.id === active.id).manifest_hash, baseline.manifest_hash)
  console.log('Kubernetes release history captured two healthy revisions and reapplied the earlier one through the UI.')

  await first.controls.getByRole('button', { name: 'Stop cluster' }).click()
  await expect.poll(() => dedicatedContainer(first.group), { timeout: 50_000 }).toBe('')
  assert.equal(running(secondContainer), 'true')
  await first.controls.getByRole('button', { name: 'Start cluster' }).click()
  await expect.poll(() => {
    try {
      return kubectl(dedicatedContainer(first.group), 'get', deployment, '--namespace=deplj-project', '-o', 'name')
    } catch { return '' }
  }, { timeout: 90_000 }).toBe(deployment)
  console.log('Two project k3s clusters ran independently. An application deployed to its assigned cluster and survived a stop and start.')

  const volumes = (target) => docker('volume', 'ls', '-q').split('\n')
    .filter((name) => name.startsWith(`${project}-${target.id}-`) && /-(data|node)$/.test(name))
  async function confirmDeletion(target) {
    await target.controls.getByRole('button', { name: 'Delete cluster', exact: true }).click()
    const dialog = target.page.getByRole('dialog', { name: 'Delete dedicated k3s cluster?' })
    await expect(dialog.getByText('This permanently deletes', { exact: false })).toBeVisible()
    return dialog
  }
  async function assertDeleted(target) {
    await expect(target.controls.getByRole('button', { name: 'Create k3s cluster' })).toBeVisible({ timeout: 60_000 })
    assert.deepEqual(volumes(target), [])
    assert.equal(dedicatedContainer(target.group), '')
    const { items } = await (await client.get('/api/clusters')).json()
    assert.ok(items.every((cluster) => cluster.id !== target.id))
  }

  const cancel = await confirmDeletion(first)
  await cancel.getByRole('button', { name: 'Cancel' }).click()
  await expect(cancel).toBeHidden()
  assert.equal(volumes(first).length, 2)

  const assigned = await confirmDeletion(first)
  await assigned.getByRole('button', { name: 'Delete cluster', exact: true }).click()
  await expect(assigned.getByText('Reassign every environment using this cluster before removing it', { exact: true })).toBeVisible()
  await assigned.getByRole('button', { name: 'Cancel' }).click()
  assert.equal(volumes(first).length, 2)

  const reassign = await client.put(`/api/environments/${environmentId}`, {
    headers,
    data: { ...source.initial_environment, cluster_id: 'bundled-local-k3s', kubernetes_namespace: 'deplj-bundled-check' },
  })
  assert.ok(reassign.ok(), await reassign.text())
  const deletable = await confirmDeletion(first)
  await deletable.getByRole('button', { name: 'Delete cluster', exact: true }).click()
  await assertDeleted(first)
  assert.equal(running(secondContainer), 'true')
  assert.equal(volumes(second).length, 2)

  await second.controls.getByRole('button', { name: 'Stop cluster' }).click()
  await expect(second.controls.getByRole('button', { name: 'Start cluster' })).toBeVisible({ timeout: 60_000 })
  assert.equal(volumes(second).length, 2)
  const holder = docker('create', '--mount', `type=volume,source=${project}-${second.id}-node,target=/held-volume`,
    docker('inspect', '--format', '{{.Config.Image}}', plane))
  try {
    const stopped = await confirmDeletion(second)
    await stopped.getByRole('button', { name: 'Delete cluster', exact: true }).click()
    await expect(second.controls.getByText('The controller could not finish deleting', { exact: false })).toBeVisible()
    const blockedRestart = await client.put(`/api/project-groups/${second.group}/bundled-k3s`, {
      headers, data: { state: 'running' },
    })
    assert.equal(blockedRestart.status(), 409, await blockedRestart.text())
  } finally {
    docker('rm', holder)
  }
  await assertDeleted(second)
  assert.equal(running(cluster), 'true')

  await first.controls.getByRole('button', { name: 'Create k3s cluster' }).click()
  const freshContainer = await connectDedicatedCluster(first)
  assert.equal(kubectl(freshContainer, 'get', deployment, '--namespace=deplj-project', '--ignore-not-found'), '')
  console.log('Guided namespace setup was repeatable, scoped to the project, and blocked system namespaces.')
  console.log('UI deletion blocked assigned clusters, removed running and stopped clusters, retried a busy volume, and permitted clean recreation.')

  if (process.env.DEPLJ_VERIFY_PROJECT_BACKUPS === '1') {
    const pvc = 'restore-check'
    const volumePath = '/persistence/proof'
    const resourceList = { apiVersion: 'v1', kind: 'List', items: [
      { apiVersion: 'v1', kind: 'PersistentVolumeClaim', metadata: { name: pvc, namespace: 'deplj-project' },
        spec: { storageClassName: 'local-path', accessModes: ['ReadWriteOnce'], resources: { requests: { storage: '16Mi' } } } },
      { apiVersion: 'v1', kind: 'Pod', metadata: { name: pvc, namespace: 'deplj-project' }, spec: {
        containers: [{ name: 'probe', image, command: ['sh', '-ec', 'sleep 3600'],
          securityContext: { runAsUser: 0 }, volumeMounts: [{ name: 'data', mountPath: '/persistence' }] }],
        volumes: [{ name: 'data', persistentVolumeClaim: { claimName: pvc } }],
      } },
    ] }
    await expect.poll(() => {
      try { return kubectl(freshContainer, '-n', 'deplj-project', 'get', 'serviceaccount/default', '--ignore-not-found', '-o', 'name') } catch { return '' }
    }, { timeout: 60_000 }).toBe('serviceaccount/default')
    docker('exec', freshContainer, 'sh', '-ec', 'printf "%s" "$1" | kubectl apply -f -', 'sh', JSON.stringify(resourceList))
    const projectKubectl = (...args) => kubectl(dedicatedContainer(first.group), '-n', 'deplj-project', ...args)
    const podReady = () => expect.poll(() => {
      try { return projectKubectl('exec', pvc, '--', 'sh', '-ec', 'test -d /persistence && printf true') } catch { return '' }
    }, { timeout: 120_000 }).toBe('true')
    await podReady()
    projectKubectl('exec', pvc, '--', 'sh', '-ec', 'printf before > "$1"', 'sh', volumePath)

    const panel = first.controls.getByRole('region', { name: 'Backups' })
    const backupsPath = `/api/project-groups/${first.group}/bundled-k3s/backups`
    const backups = async () => {
      const response = await client.get(backupsPath)
      assert.ok(response.ok(), await response.text())
      return response.json()
    }
    const finish = async (kind) => {
      await expect.poll(async () => {
        const { operation, busy } = await backups()
        if (operation?.kind !== kind || busy) return null
        assert.notEqual(operation.status, 'failed', operation.detail)
        return operation.status
      }, { timeout: 150_000 }).toBe('succeeded')
    }

    await panel.getByRole('button', { name: 'Create backup' }).click()
    await finish('backup')
    const backup = (await backups()).items.find((item) => item.kind === 'manual')
    assert.ok(backup)
    assert.equal(backup.external_volumes, 0)
    const download = await client.get(`${backupsPath}/${backup.id}/download`)
    assert.ok(download.ok())
    const encrypted = await download.body()
    assert.ok(encrypted.subarray(0, 22).toString().startsWith('age-encryption.org/v1'))
    assert.equal(createHash('sha256').update(encrypted).digest('hex'), backup.sha256)

    await podReady()
    if (process.env.DEPLJ_VERIFY_RESTORE_DRILLS === '1') {
      const currentContainer = dedicatedContainer(first.group)
      const rejected = await client.post(`/api/project-groups/${second.group}/bundled-k3s/backups/${backup.id}/drill`, { headers })
      assert.equal(rejected.status(), 404, await rejected.text())
      await panel.getByRole('button', { name: 'Run restore drill' }).click()
      await finish('drill')
      const drill = (await backups()).last_drill
      assert.equal(drill.backup_id, backup.id)
      assert.equal(drill.volumes, 1)
      assert.equal(dedicatedContainer(first.group), currentContainer)
      assert.equal(projectKubectl('exec', pvc, '--', 'cat', volumePath), 'before')
      assert.equal(docker('ps', '-aq', '--filter', `label=io.deplj.bundle=${project}`, `--filter=label=io.deplj.drill=${drill.id}`), '')
      assert.ok(docker('volume', 'ls', '-q').split('\n').every((name) => !name.includes(`-drill-${drill.id}`)))
      console.log('The isolated restore drill booted the restored API, checked a local volume, and cleaned up without restarting the live cluster.')
    }
    projectKubectl('exec', pvc, '--', 'sh', '-ec', 'printf after > "$1"', 'sh', volumePath)
    await panel.getByRole('button', { name: 'Restore', exact: true }).click()
    await first.page.getByRole('dialog', { name: 'Restore dedicated k3s cluster?' })
      .getByRole('button', { name: 'Restore cluster' }).click()
    await finish('restore')
    await podReady()
    assert.equal(projectKubectl('exec', pvc, '--', 'cat', volumePath), 'before')
    const recovery = (await backups()).items.find((item) => item.kind === 'recovery')
    assert.ok(recovery)
    await first.controls.getByRole('button', { name: 'Reconnect cluster' }).click()
    await expect(first.controls.getByText('Connected. Choose this cluster', { exact: false })).toBeVisible()

    const deleteRestored = await confirmDeletion(first)
    await deleteRestored.getByRole('button', { name: 'Delete cluster', exact: true }).click()
    await assertDeleted(first)
    assert.ok((await backups()).items.some((item) => item.id === backup.id))
    await panel.getByRole('listitem').filter({ hasNotText: 'pre-restore copy' })
      .getByRole('button', { name: 'Restore', exact: true }).click()
    await first.page.getByRole('dialog', { name: 'Restore dedicated k3s cluster?' })
      .getByRole('button', { name: 'Restore cluster' }).click()
    await finish('restore')
    await podReady()
    assert.equal(projectKubectl('exec', pvc, '--', 'cat', volumePath), 'before')
    const freshlyConnected = await connectDedicatedCluster(first)
    assert.equal(running(freshlyConnected), 'true')
    console.log('Encrypted backup and restore recovered a real persistent volume, including after cluster deletion.')
  }

} finally {
  await browser.close()
}
