import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { randomBytes } from 'node:crypto'
import { fileURLToPath } from 'node:url'
import { expect, request } from '@playwright/test'

export const workloadImage = 'docker.io/nginxinc/nginx-unprivileged@sha256:b5047b9b76845eac124358373c6852377c52e4b05834a47647e955dd91cb8f1e'
const sqliteImage = 'node:24-alpine@sha256:116b800c3754b440ee0aa3ed2f20f5bf3d99a554bfd9adeea09ea8017f6e85f5'
const stack = fileURLToPath(new URL('../../deploy/lab/compose.workloads.yaml', import.meta.url))

export async function awaitValue(read, value, timeout = 120_000) {
  await expect.poll(read, { timeout, intervals: [500, 1000, 2500] }).toEqual(value)
}

export async function runWorkloadLab(run, { withDocker = true } = {}) {
  const name = `deplj-workloads-${randomBytes(5).toString('hex')}`
  const image = process.env.DEPLJ_ACCEPTANCE_IMAGE || 'deplj:approval-acceptance'
  const setupToken = randomBytes(32).toString('hex')
  const env = { ...process.env, DEPLJ_ACCEPTANCE_IMAGE: image, DEPLJ_ACCEPTANCE_SETUP_TOKEN: setupToken }
  const docker = (...args) => execFileSync('docker', args, { env, encoding: 'utf8', timeout: 240_000 })
  const compose = (...args) => docker('compose', '-p', name, '-f', stack, ...args)
  const kubectl = (...args) => compose('exec', '-T', 'k3s', 'kubectl', ...args)
  const clients = []
  docker('image', 'inspect', image)
  console.log(`Starting isolated acceptance stack ${name}`)
  let succeeded = false
  try {
    compose('up', '-d', 'deplj', 'k3s', ...(withDocker ? ['docker'] : []))
    const loopbackOrigin = () => {
      const port = compose('port', 'deplj', '8080').trim().match(/^127\.0\.0\.1:(\d+)$/)?.[1]
      assert.ok(port, 'The disposable control plane must be bound to loopback')
      return `http://127.0.0.1:${port}`
    }
    let origin = loopbackOrigin()
    const contexts = async () => {
      const http = await request.newContext({ timeout: 30_000 })
      clients.push(http)
      let csrf
      return async (method, path, body, status = 200) => {
        const response = await http.fetch(`${origin}/api${path}`, { method, data: body, headers: csrf ? { 'x-csrf-token': csrf } : {}, maxRedirects: 0 })
        const result = await response.json().catch(() => ({}))
        assert.equal(response.status(), status, `${method} ${path}: ${result.error?.message || response.status()}`)
        if (result.csrf_token) csrf = result.csrf_token
        return result
      }
    }
    const waitLive = () => awaitValue(
      () => fetch(`${origin}/health/live`, { signal: AbortSignal.timeout(3000) }).then((response) => response.ok).catch(() => false),
      true,
    )
    await waitLive()
    if (withDocker) {
      await awaitValue(() => {
        try {
          return compose('exec', '-T', 'deplj', 'docker', 'info', '--format', '{{.ServerVersion}}').trim().length > 0
        } catch { return false }
      }, true)
    }
    await awaitValue(() => {
      try { return kubectl('get', '--raw=/readyz').trim() === 'ok' } catch { return false }
    }, true, 180_000)
    const owner = await contexts()
    const ownerCredentials = { username: 'acceptance-owner', password: randomBytes(24).toString('hex') }
    const dockerAddress = withDocker
      ? docker('inspect', '--format', '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}', compose('ps', '-q', 'docker').trim()).trim()
      : '127.0.0.1'
    assert.match(dockerAddress, /^\d+\.\d+\.\d+\.\d+$/)
    await owner('POST', '/setup', { ...ownerCredentials, setup_token: setupToken, public_url: origin, host_address: dockerAddress })
    const kubeconfig = compose('exec', '-T', 'k3s', 'cat', '/etc/rancher/k3s/k3s.yaml').replace('https://127.0.0.1:6443', 'https://k3s:6443')
    const { id: clusterId } = await owner('POST', '/clusters', { name: 'Acceptance k3s', provider: 'kubernetes', distribution: 'k3s', kubeconfig }, 201)
    const connected = await owner('POST', `/clusters/${clusterId}/test`)
    assert.equal(connected.reachable, true, connected.detail)

    // Timing fixtures target only the new stack's SQLite volume. Application
    // writes and worker execution still go through the running control plane.
    const sql = (statement, ...parameters) => {
      const id = compose('ps', '-q', 'deplj').trim()
      assert.equal(docker('inspect', '--format', '{{ index .Config.Labels "com.docker.compose.project" }}', id).trim(), name)
      docker('run', '--rm', '--network', 'none', '--volumes-from', id, sqliteImage, 'node', '-e', `
        const { DatabaseSync } = require('node:sqlite')
        const db = new DatabaseSync('/var/lib/deplj/deplj.db')
        db.exec('PRAGMA busy_timeout=5000')
        db.prepare(process.argv[1]).run(...JSON.parse(process.argv[2]))
      `, statement, JSON.stringify(parameters))
    }
    const restart = async () => {
      compose('restart', 'deplj')
      origin = loopbackOrigin()
      await waitLive()
    }
    const watchJob = async (id) => {
      await awaitValue(async () => {
        const job = (await owner('GET', '/jobs')).items.find((item) => item.id === id)
        if (job?.status === 'failed') throw new Error(`Job ${id} failed: ${job.error_message}`)
        return job?.status
      }, 'succeeded')
    }
    await run({ owner, contexts, kubectl, compose, sql, restart, watchJob, clusterId })
    succeeded = true
  } finally {
    await Promise.all(clients.map((client) => client.dispose()))
    if (succeeded || process.env.DEPLJ_ACCEPTANCE_KEEP_FAILED !== '1') {
      if (!succeeded) {
        try { process.stderr.write(compose('logs', '--no-color', '--tail=60', 'deplj')) } catch { /* preserve the test failure */ }
      }
      compose('down', '--volumes', '--remove-orphans')
    } else {
      console.error(`Preserved failed acceptance stack ${name}`)
    }
  }
}

export function namespaceManifest(name, namespace, services) {
  return `apiVersion: deplj.io/v1alpha1\nkind: Application\nmetadata: ${JSON.stringify({ name, namespace })}\nspec: ${JSON.stringify({ services })}\n`
}

export async function submitKubernetesPlan(owner, cluster, manifest, environmentId) {
  const body = { manifest, environment_id: environmentId }
  const plan = await owner('POST', '/applications/plan', body)
  assert.equal(plan.production_ready, true)
  return owner('POST', `/clusters/${cluster}/applications/apply`, { ...body, plan_hash: plan.manifest_hash }, 202)
}
