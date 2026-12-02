import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { randomBytes } from 'node:crypto'
import { readFile } from 'node:fs/promises'
import { chromium, expect } from '@playwright/test'

const base = new URL(process.env.DEPLJ_ACCEPTANCE_BASE_URL)
const fixture = process.env.DEPLJ_BUNDLED_ACCEPTANCE_PROJECT
const source = process.env.DEPLJ_UPGRADE_ACCEPTANCE_SOURCE
const target = process.env.DEPLJ_UPGRADE_ACCEPTANCE_TARGET
const image = 'docker.io/nginxinc/nginx-unprivileged@sha256:b5047b9b76845eac124358373c6852377c52e4b05834a47647e955dd91cb8f1e'
assert.equal(base.hostname, '127.0.0.1')
assert.match(fixture, /^deplj-bundled-check-[a-z0-9]+$/)
assert.match(source, /^rancher\/k3s:/)
assert.match(target, /^rancher\/k3s:/)
const docker = (...args) => execFileSync('docker', args, { encoding: 'utf8', timeout: 20_000, stdio: ['ignore', 'pipe', 'pipe'] }).trim()

const browser = await chromium.launch()
try {
  const page = await browser.newPage({ baseURL: base.origin })
  const client = page.request
  const setup = await client.post('/api/setup', { data: {
    setup_token: (await readFile(process.env.DEPLJ_BUNDLED_ACCEPTANCE_TOKEN_FILE, 'utf8')).trim(),
    username: 'upgrade-owner',
    password: randomBytes(24).toString('hex'),
    public_url: base.origin,
    host_address: '127.0.0.1',
  } })
  assert.ok(setup.ok())
  const headers = { 'x-csrf-token': (await setup.json()).csrf_token }
  const created = await client.post('/api/project-groups', { headers, data: { name: 'k3s upgrade fixture' } })
  assert.equal(created.status(), 201, await created.text())
  const { id } = await created.json()
  assert.match(id, /^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/)
  const path = `/api/project-groups/${id}/bundled-k3s`
  const container = () => docker('ps', '-q', '--filter', `label=io.deplj.bundle=${fixture}`, '--filter', `label=io.deplj.project-k3s=${id}`)
  const runningImage = () => {
    try { return docker('inspect', '--format', '{{.Config.Image}}', container()) } catch { return '' }
  }
  const kubectl = (...args) => docker('exec', container(), 'kubectl', '-n', 'deplj-project', ...args)
  const pollKubectl = (...args) => {
    try { return kubectl(...args) } catch { return '' }
  }
  const backupView = async () => {
    const response = await client.get(`${path}/backups`)
    assert.ok(response.ok(), await response.text())
    return response.json()
  }

  await page.goto(`/projects/groups/${id}`)
  await page.getByRole('button', { name: 'Create k3s cluster' }).click()
  await page.getByRole('button', { name: 'Connect cluster', exact: true }).click({ timeout: 120_000 })
  await expect(page.getByText('Connected. Choose this cluster', { exact: false })).toBeVisible()
  assert.equal(runningImage(), source)
  await expect.poll(() => pollKubectl('get', 'serviceaccount/default', '--ignore-not-found', '-o', 'name'), { timeout: 60_000 }).toBe('serviceaccount/default')
  const pvc = 'upgrade-proof'
  const resources = { apiVersion: 'v1', kind: 'List', items: [
    { apiVersion: 'v1', kind: 'PersistentVolumeClaim', metadata: { name: pvc, namespace: 'deplj-project' },
      spec: { storageClassName: 'local-path', accessModes: ['ReadWriteOnce'], resources: { requests: { storage: '16Mi' } } } },
    { apiVersion: 'v1', kind: 'Pod', metadata: { name: pvc, namespace: 'deplj-project' }, spec: {
      containers: [{ name: 'probe', image, command: ['sh', '-ec', 'sleep 3600'],
        securityContext: { runAsUser: 0 }, volumeMounts: [{ name: 'proof', mountPath: '/proof' }] }],
      volumes: [{ name: 'proof', persistentVolumeClaim: { claimName: pvc } }],
    } },
  ] }
  docker('exec', container(), 'sh', '-ec', 'printf "%s" "$1" | kubectl apply -f -', 'sh', JSON.stringify(resources))
  await expect.poll(() => pollKubectl('exec', pvc, '--', 'sh', '-ec', 'test -d /proof && printf ready'), { timeout: 120_000 }).toBe('ready')
  kubectl('exec', pvc, '--', 'sh', '-ec', 'printf retained > /proof/value')
  const unconfirmed = await client.post(`${path}/upgrade`, { headers, data: { current: source, target, confirmed: false } })
  assert.equal(unconfirmed.status(), 400)

  async function reviewUpgrade() {
    await page.getByRole('button', { name: 'Review k3s upgrade' }).click({ timeout: 90_000 })
    const dialog = page.getByRole('dialog', { name: 'Upgrade this project k3s cluster?' })
    await expect(dialog.getByText(source, { exact: true })).toBeVisible()
    await expect(dialog.getByText(target, { exact: true })).toBeVisible()
    await expect(dialog.getByRole('button', { name: 'Upgrade k3s' })).toBeDisabled()
    await dialog.getByLabel('I have reviewed the target and can stop this cluster now.').check()
    await dialog.getByRole('button', { name: 'Upgrade k3s' }).click()
    await expect(dialog).toBeHidden()
  }
  await reviewUpgrade()
  await expect.poll(runningImage, { timeout: 150_000, intervals: [100, 250, 500] }).toBe(target)
  const candidate = container()
  assert.equal(docker('inspect', '--format', '{{.Config.Image}}', candidate), target)
  docker('stop', '-t', '0', candidate)
  await expect.poll(async () => (await backupView()).operation?.status, { timeout: 120_000 }).toBe('failed')
  await expect.poll(runningImage, { timeout: 90_000 }).toBe(source)
  await expect.poll(() => pollKubectl('exec', pvc, '--', 'cat', '/proof/value'), { timeout: 120_000 }).toBe('retained')

  await reviewUpgrade()
  await expect.poll(async () => {
    const view = await backupView()
    if (view.busy || view.runtime_image !== target) return null
    return view.operation?.status
  }, { timeout: 150_000 }).toBe('succeeded')
  const view = await backupView()
  assert.ok(view.items.some((item) => item.id === view.operation.id && item.image === source && item.kind === 'pre-upgrade'))
  assert.equal(runningImage(), target)
  await expect.poll(() => pollKubectl('exec', pvc, '--', 'cat', '/proof/value'), { timeout: 120_000 }).toBe('retained')
  const probe = await client.post(`/api/clusters/project-k3s-${id}/test`, { headers })
  assert.equal((await probe.json()).reachable, true)
  const recovery = view.rollback_backup
  assert.equal(recovery.id, view.operation.id)
  assert.equal(recovery.image, source)

  await page.getByRole('button', { name: 'Stop cluster' }).click()
  await expect.poll(container, { timeout: 60_000 }).toBe('')
  await page.getByRole('button', { name: 'Start cluster' }).click()
  await expect.poll(runningImage, { timeout: 90_000 }).toBe(target)
  await expect.poll(() => pollKubectl('exec', pvc, '--', 'cat', '/proof/value'), { timeout: 120_000 }).toBe('retained')
  await page.getByRole('button', { name: 'Create backup', exact: true }).click()
  await expect.poll(async () => {
    const data = await backupView()
    return !data.busy && data.items.some((item) => item.kind === 'manual' && item.image === target)
  }, { timeout: 90_000 }).toBe(true)
  console.log('The reviewed upgrade recovered from a stopped candidate, then upgraded a live PVC workload and kept the new image through stop/start.')

  const rollbackRequest = { current: target, target: source, backup_id: recovery.id, sha256: recovery.sha256 }
  const unconfirmedRollback = await client.post(`${path}/rollback`, { headers, data: { ...rollbackRequest, confirmed: false } })
  assert.equal(unconfirmedRollback.status(), 400)
  const staleRollback = await client.post(`${path}/rollback`, {
    headers, data: { ...rollbackRequest, sha256: '0'.repeat(64), confirmed: true },
  })
  assert.equal(staleRollback.status(), 409)
  const manual = (await backupView()).items.find((item) => item.kind === 'manual')
  const arbitraryRollback = await client.post(`${path}/rollback`, {
    headers, data: { ...rollbackRequest, backup_id: manual.id, sha256: manual.sha256, confirmed: true },
  })
  assert.equal(arbitraryRollback.status(), 409)
  // Simulate the active pointer written by the original upgrade release.
  docker('exec', `${fixture}-runtime-controller-1`, 'sh', '-ec',
    'jq "del(.rollback_backup)" "$1" > "$1.legacy" && mv "$1.legacy" "$1"',
    'sh', `/run/deplj-runtimes/project-k3s-${id}.active`)
  assert.equal((await backupView()).rollback_backup.id, recovery.id)
  const sameVersionRestore = await client.post(`${path}/backups/${manual.id}/restore`, {
    headers, data: { confirm: `restore:${manual.id}` },
  })
  assert.equal(sameVersionRestore.status(), 202, await sameVersionRestore.text())
  const restoreId = (await sameVersionRestore.json()).id
  await expect.poll(async () => {
    const data = await backupView()
    return !data.busy && data.operation?.id === restoreId && data.operation?.status
  }, { timeout: 150_000 }).toBe('succeeded')
  assert.equal((await backupView()).rollback_backup.id, recovery.id)
  await expect.poll(() => pollKubectl('exec', pvc, '--', 'cat', '/proof/value'), { timeout: 120_000 }).toBe('retained')
  kubectl('exec', pvc, '--', 'sh', '-ec', 'printf upgraded > /proof/value')

  async function reviewRollback() {
    await page.getByRole('button', { name: 'Review k3s rollback' }).click({ timeout: 90_000 })
    const dialog = page.getByRole('dialog', { name: 'Roll back this project k3s cluster?' })
    await expect(dialog.getByText(target, { exact: true })).toBeVisible()
    await expect(dialog.getByText(source, { exact: true })).toBeVisible()
    await expect(dialog.getByText('Restore point', { exact: false }).first()).toBeVisible()
    await expect(dialog.getByRole('button', { name: 'Roll back k3s' })).toBeDisabled()
    await dialog.getByLabel('I understand that this replaces live cluster data with the selected restore point.').check()
    await dialog.getByRole('button', { name: 'Roll back k3s' }).click()
    await expect(dialog).toBeHidden()
    return (await backupView()).operation.id
  }

  const failedRollback = await reviewRollback()
  await expect.poll(runningImage, { timeout: 150_000, intervals: [100, 250, 500] }).toBe(source)
  docker('stop', '-t', '0', container())
  await expect.poll(async () => {
    const data = await backupView()
    return !data.busy && data.operation?.id === failedRollback && data.operation?.status
  }, { timeout: 120_000 }).toBe('failed')
  await expect.poll(runningImage, { timeout: 90_000 }).toBe(target)
  await expect.poll(() => pollKubectl('exec', pvc, '--', 'cat', '/proof/value'), { timeout: 120_000 }).toBe('upgraded')

  await page.getByRole('button', { name: 'Stop cluster' }).click()
  await expect.poll(container, { timeout: 60_000 }).toBe('')
  const completedRollback = await reviewRollback()
  await expect.poll(async () => {
    const data = await backupView()
    return !data.busy && data.operation?.id === completedRollback && data.operation?.status
  }, { timeout: 150_000 }).toBe('succeeded')
  assert.equal(container(), '')
  const rolledBack = await backupView()
  assert.equal(rolledBack.runtime_image, source)
  assert.equal(rolledBack.rollback_backup, null)
  assert.ok(rolledBack.items.some((item) => item.id === completedRollback && item.image === target && item.kind === 'pre-rollback'))
  await page.getByRole('button', { name: 'Start cluster' }).click()
  await expect.poll(runningImage, { timeout: 90_000 }).toBe(source)
  await expect.poll(() => pollKubectl('exec', pvc, '--', 'cat', '/proof/value'), { timeout: 120_000 }).toBe('retained')
  const rolledBackProbe = await client.post(`/api/clusters/project-k3s-${id}/test`, { headers })
  assert.equal((await rolledBackProbe.json()).reachable, true)
  console.log('Reviewed rollback preserved current data after a failed candidate, then restored the earlier image and volume data from a stopped cluster.')
} finally {
  await browser.close()
}
