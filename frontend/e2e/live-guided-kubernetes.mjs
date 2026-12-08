import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { randomBytes } from 'node:crypto'
import { readFile } from 'node:fs/promises'
import { chromium, expect } from '@playwright/test'

const baseURL = new URL(process.env.DEPLJ_ACCEPTANCE_BASE_URL || 'http://127.0.0.1:8084')
assert.ok(['127.0.0.1', 'localhost', '[::1]'].includes(baseURL.hostname), 'Use a loopback DEEPLOi acceptance instance')
const container = process.env.DEPLJ_GUIDED_K3S_CONTAINER || 'deplj-acceptance-k3s-1'
const docker = (...args) => execFileSync('docker', args, { encoding: 'utf8', timeout: 20_000 })
const labels = JSON.parse(docker('inspect', '--format', '{{json .Config.Labels}}', container))
assert.ok(
  labels['com.docker.compose.project'] === 'deplj-acceptance' && labels['com.docker.compose.service'] === 'k3s' ||
  labels['dev.deplj.purpose'] === 'release-acceptance',
  'This gate requires a dedicated acceptance k3s container',
)
const kubectl = (...args) => docker('exec', container, 'kubectl', ...args)
const namespace = `deplj-guided-${randomBytes(4).toString('hex')}`
const appName = 'home-status'
const image = 'docker.io/nginxinc/nginx-unprivileged@sha256:b5047b9b76845eac124358373c6852377c52e4b05834a47647e955dd91cb8f1e'
const username = process.env.DEPLJ_ACCEPTANCE_USERNAME || 'acceptance-owner'
const password = process.env.DEPLJ_ACCEPTANCE_PASSWORD || 'acceptance-only correct horse battery staple'
const browser = await chromium.launch()
let connectionId
let namespaceCreated = false

try {
  const page = await browser.newPage({ baseURL: baseURL.origin, viewport: { width: 390, height: 820 } })
  const api = page.request
  const tokenFile = process.env.DEPLJ_GUIDED_SETUP_TOKEN_FILE
  const authentication = tokenFile
    ? await api.post('/api/setup', { data: {
      setup_token: (await readFile(tokenFile, 'utf8')).trim(), username, password, public_url: baseURL.origin, host_address: '127.0.0.1',
    } })
    : await api.post('/api/auth/login', { data: { username, password } })
  assert.ok(authentication.ok(), 'Authenticate to the acceptance control plane')
  const { csrf_token: csrf } = await (await api.get('/api/auth/me')).json()
  assert.ok(csrf, 'The authentication response must supply a CSRF token')
  const headers = { 'x-csrf-token': csrf }
  const address = process.env.DEPLJ_GUIDED_K3S_ADDRESS || 'k3s:6443'
  const kubeconfig = docker('exec', container, 'cat', '/etc/rancher/k3s/k3s.yaml')
    .replace('https://127.0.0.1:6443', `https://${address}`)
  const registration = await api.post('/api/clusters', { headers, data: {
    name: `Guided acceptance ${namespace}`, provider: 'kubernetes', distribution: 'k3s', default_namespace: namespace, kubeconfig,
  } })
  assert.ok(registration.ok(), `Register the disposable k3s connection (HTTP ${registration.status()})`)
  connectionId = (await registration.json()).id

  try {
    const test = await api.post(`/api/clusters/${connectionId}/test`, { headers })
    assert.equal((await test.json()).reachable, true, 'DEEPLOi must reach the disposable cluster')

    await page.goto('/applications?deploy=true')
    await page.getByRole('link', { name: /Image on Kubernetes/ }).click()
    const planner = page.getByRole('dialog', { name: 'Plan and apply an application' })
    const target = planner.getByRole('button', { name: /^Target cluster/ })
    await target.click()
    await planner.getByRole('option', { name: `Guided acceptance ${namespace}` }).getByRole('button').click()
    await planner.getByRole('textbox', { name: 'Application name', exact: true }).fill(appName)
    await planner.getByRole('textbox', { name: /^Namespace/ }).fill(namespace)
    await planner.getByRole('textbox', { name: /^Container image/ }).fill(image)
    await planner.getByRole('spinbutton', { name: /^Container port/ }).fill('8080')

    const validate = planner.getByRole('button', { name: 'Validate and render' })
    const review = page.waitForResponse((response) => response.url().endsWith('/api/applications/plan'))
    await validate.click()
    const plan = await (await review).json()
    assert.equal(plan.production_ready, true)
    assert.equal(plan.components.length, 1)
    assert.equal(plan.components[0].replicas, 1)
    assert.match(plan.manifest_yaml, /type: ClusterIP/)
    assert.doesNotMatch(plan.manifest_yaml, /kind: Namespace/)

    const apply = planner.getByRole('button', { name: 'Apply to cluster' })
    await apply.click()
    await expect(planner.getByRole('status')).toContainText('Application queued')
    const application = async () => {
      const result = await api.get(`/api/clusters/${connectionId}/applications`)
      return (await result.json()).items.find((item) => item.application === appName)
    }
    await expect.poll(async () => (await application())?.last_error, { timeout: 30_000 })
      .toContain('Create the dedicated namespace')
    assert.equal(kubectl('get', 'namespace', namespace, '--ignore-not-found', '-o', 'name').trim(), '')

    kubectl('create', 'namespace', namespace)
    namespaceCreated = true
    kubectl('create', 'secret', 'generic', 'app-runtime', '-n', namespace, '--from-literal=api-token=acceptance-fixture')
    await planner.getByRole('button', { name: 'Edit variables for app' }).click()
    const variables = planner.getByRole('form', { name: 'Variables for app' })
    await variables.getByRole('button', { name: 'Import .env' }).click()
    await variables.getByLabel('.env contents').fill('APP_MODE=false\nLOG_LEVEL="info"')
    await expect(variables.getByText('2 new, 0 to replace')).toBeVisible()
    await variables.getByRole('button', { name: 'Import variables' }).click()
    await variables.getByRole('button', { name: 'Add Secret reference' }).click()
    const reference = variables.getByRole('group', { name: 'Secret reference 3' })
    await reference.getByRole('textbox', { name: 'Variable name' }).fill('API_TOKEN')
    await reference.getByRole('textbox', { name: 'Secret name' }).fill('app-runtime')
    await reference.getByRole('textbox', { name: 'Secret key' }).fill('api-token')
    await expect(apply).toBeDisabled()
    await variables.getByRole('button', { name: 'Update plan' }).click()
    await expect(planner.getByText('Variables updated in the plan.', { exact: false })).toBeVisible()
    await planner.getByRole('button', { name: 'Edit variables for app' }).click()
    await expect(planner.getByRole('group', { name: 'Plain value 1' }).getByRole('textbox', { name: 'Value', exact: true })).toHaveValue('false')
    await planner.getByRole('button', { name: 'Cancel edits' }).click()
    const retry = page.waitForResponse((response) => response.url().endsWith(`/${connectionId}/applications/apply`))
    await apply.click()
    const result = await retry
    assert.ok(result.ok(), `Queue retry after provisioning the namespace (HTTP ${result.status()})`)
    const { job_id: retryId } = await result.json()
    await expect.poll(async () => {
      const item = await application()
      return item?.job_id === retryId && item.status
    }, { timeout: 135_000, intervals: [500, 1000, 2500] }).toBe('ready')

    const deployed = await application()
    assert.equal(deployed.drift_state.status, 'clear')
    assert.ok(deployed.drift_state.resources.every((resource) => resource.managed_by_deplj))
    assert.equal(kubectl('get', '-n', namespace, 'service/home-status-app', '-o', 'jsonpath={.spec.type}'), 'ClusterIP')
    const [pod] = JSON.parse(kubectl('get', 'pods', '-n', namespace, '-l', 'app.kubernetes.io/component=app', '-o', 'json')).items
    assert.equal(kubectl('exec', '-n', namespace, pod.metadata.name, '--', 'printenv', 'APP_MODE').trim(), 'false')
    assert.equal(kubectl('exec', '-n', namespace, pod.metadata.name, '--', 'printenv', 'LOG_LEVEL').trim(), 'info')
    assert.equal(kubectl('exec', '-n', namespace, pod.metadata.name, '--', 'sh', '-c', 'test "$API_TOKEN" = acceptance-fixture'), '')
    console.log('The running Kubernetes pod received the plain value and resolved the namespaced Secret reference.')

    await planner.getByRole('button', { name: /app scaling mode Single instance/ }).click()
    await planner.getByRole('option', { name: /^Fixed replicas/ }).getByRole('button').click()
    await planner.getByRole('spinbutton', { name: 'Replicas', exact: true }).fill('2')
    await planner.getByRole('button', { name: 'Update app' }).click()
    await expect(planner.getByText('Fixed · 2')).toBeVisible()
    const scaled = page.waitForResponse((response) => response.url().endsWith(`/${connectionId}/applications/apply`))
    await apply.click()
    const scaleResult = await scaled
    assert.ok(scaleResult.ok(), `Queue reviewed scaling change (HTTP ${scaleResult.status()})`)
    const { job_id: scaleJob } = await scaleResult.json()
    await expect.poll(async () => {
      const item = await application()
      return item?.job_id === scaleJob && item.status
    }, { timeout: 135_000, intervals: [500, 1000, 2500] }).toBe('ready')
    assert.equal(kubectl('get', '-n', namespace, 'deployment/home-status-app', '-o', 'jsonpath={.status.readyReplicas}'), '2')

    let expectedReplicas = '2'
    if (process.env.DEPLJ_GUIDED_HPA === '1') {
      await planner.getByRole('button', { name: /app scaling mode Fixed replicas/ }).click()
      await planner.getByRole('option', { name: /^Automatic scaling/ }).getByRole('button').click()
      await planner.getByRole('spinbutton', { name: 'Minimum replicas', exact: true }).fill('2')
      await planner.getByRole('spinbutton', { name: 'Maximum replicas', exact: true }).fill('3')
      await expect(planner.getByRole('spinbutton', { name: 'CPU target (%)', exact: true })).toHaveValue('')
      await planner.getByRole('spinbutton', { name: 'Memory target (%)', exact: true }).fill('1')
      await planner.getByRole('textbox', { name: 'Memory request', exact: true }).fill('64Mi')
      await planner.getByRole('button', { name: 'Update app' }).click()
      await expect(planner.getByText('Automatic · 2 to 3')).toBeVisible()
      const autoQueued = page.waitForResponse((response) => response.url().endsWith(`/${connectionId}/applications/apply`))
      await apply.click()
      assert.ok((await autoQueued).ok(), 'Queue the memory-only autoscaling policy')
      await expect.poll(() => kubectl('get', '-n', namespace, 'hpa/home-status-app', '--ignore-not-found', '-o', 'jsonpath={.spec.metrics[*].resource.name}'),
        { timeout: 60_000, intervals: [1000, 2500] }).toBe('memory')
      await expect.poll(() => kubectl('get', '-n', namespace, 'deployment/home-status-app', '-o', 'jsonpath={.status.readyReplicas}'),
        { timeout: 150_000, intervals: [1000, 3000] }).toBe('3')
      expectedReplicas = '3'
      console.log('The memory-only HPA raised the deployment to three ready replicas.')
      if (process.env.DEPLJ_GUIDED_HPA_SCALE_DOWN === '1') {
        const hpa = () => JSON.parse(kubectl('get', '-n', namespace, 'hpa/home-status-app', '-o', 'json'))
        assert.equal(hpa().spec.behavior.scaleDown.stabilizationWindowSeconds, 300)
        await planner.getByRole('spinbutton', { name: 'Memory target (%)', exact: true }).fill('95')
        await planner.getByRole('button', { name: 'Update app' }).click()
        await expect(planner.getByText('Memory 95%')).toBeVisible()
        const downQueued = page.waitForResponse((response) => response.url().endsWith(`/${connectionId}/applications/apply`))
        await apply.click()
        assert.ok((await downQueued).ok(), 'Queue the higher memory target with the same replica bounds')
        await expect.poll(() => hpa().spec.metrics[0].resource.target.averageUtilization,
          { timeout: 60_000 }).toBe(95)
        await expect.poll(() => hpa().status.desiredReplicas,
          { timeout: 420_000, intervals: [2500, 5000] }).toBe(2)
        await expect.poll(() => kubectl('get', '-n', namespace, 'deployment/home-status-app', '-o', 'jsonpath={.status.readyReplicas}'),
          { timeout: 90_000, intervals: [1000, 2500] }).toBe('2')
        expectedReplicas = '2'
        console.log('The HPA returned to two ready replicas with the same bounds and the higher memory target.')
      }
    }

    await planner.getByRole('button', { name: 'Close', exact: true }).click()
    const row = page.locator('article').filter({ has: page.getByRole('heading', { name: appName, exact: true }) })
    await expect(row.getByText('Ready', { exact: true })).toBeVisible()

    const disconnect = await api.delete(`/api/clusters/${connectionId}`, { headers })
    assert.ok(disconnect.ok(), 'Disconnect the temporary connection after rollout')
    connectionId = null
    assert.equal(kubectl('get', '-n', namespace, 'deployment/home-status-app', '-o', 'jsonpath={.status.readyReplicas}'), expectedReplicas)
    console.log('Guided k3s fixed scaling reached two ready replicas. Disconnect preserved the workload.')
  } finally {
    if (connectionId) await api.delete(`/api/clusters/${connectionId}`, { headers })
  }
} finally {
  await browser.close()
  if (namespaceCreated) kubectl('delete', 'namespace', namespace, '--ignore-not-found', '--wait=false')
}
