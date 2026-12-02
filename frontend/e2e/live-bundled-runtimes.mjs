import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { randomBytes } from 'node:crypto'
import { readFile } from 'node:fs/promises'
import { chromium, expect } from '@playwright/test'

const baseURL = new URL(process.env.DEPLJ_ACCEPTANCE_BASE_URL)
const project = process.env.DEPLJ_BUNDLED_ACCEPTANCE_PROJECT || ''
assert.equal(baseURL.hostname, '127.0.0.1')
assert.match(project, /^deplj-bundled-check-[a-z0-9]+$/)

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
  const page = await browser.newPage({ baseURL: baseURL.origin })
  const client = page.request
  const setup = await client.post('/api/setup', { data: {
    setup_token: (await readFile(process.env.DEPLJ_BUNDLED_ACCEPTANCE_TOKEN_FILE, 'utf8')).trim(),
    username: 'acceptance-owner',
    password: randomBytes(24).toString('hex'),
    public_url: baseURL.origin,
    host_address: '127.0.0.1',
  } })
  assert.ok(setup.ok())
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
  engineCli('run', '-d', '--name', 'bundled-web', '--restart', 'unless-stopped', '-p', '22000:8080',
    'docker.io/nginxinc/nginx-unprivileged@sha256:b5047b9b76845eac124358373c6852377c52e4b05834a47647e955dd91cb8f1e')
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
  console.log('Both bundled runtimes started and stopped independently through the UI and kept their data.')
} finally {
  await browser.close()
}
