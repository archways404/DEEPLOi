import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { createHmac, randomBytes, randomUUID } from 'node:crypto'
import { readFile, writeFile } from 'node:fs/promises'
import { isAbsolute } from 'node:path'
import { setTimeout } from 'node:timers/promises'
import { chromium, expect } from '@playwright/test'

const url = new URL(process.env.DEPLJ_ACCEPTANCE_BASE_URL || 'http://127.0.0.1:18751')
assert.ok(['127.0.0.1', 'localhost', '[::1]'].includes(url.hostname), 'Use a loopback acceptance instance')
const tokenFile = process.env.DEPLJ_BRANCH_SETUP_TOKEN_FILE
const fixture = process.env.DEPLJ_BRANCH_FIXTURE
assert.ok(tokenFile && fixture && isAbsolute(fixture), 'Use a fresh control plane and a dedicated, empty Git fixture directory')
const lab = process.env.DEPLJ_BRANCH_K3S_CONTAINER || 'deplj-rc-k3s'
const docker = (...args) => execFileSync('docker', args, { encoding: 'utf8', timeout: 25_000 }).trim()
const purpose = docker('inspect', '--format', '{{index .Config.Labels "dev.deplj.purpose"}}', lab)
assert.equal(purpose, 'release-acceptance', 'Use the labeled disposable k3s lab')
const kubectl = (...args) => docker('exec', lab, 'kubectl', ...args)
const git = (...args) => execFileSync('git', ['-C', fixture, ...args], { encoding: 'utf8', timeout: 20_000 }).trim()
const app = `branch-${randomBytes(4).toString('hex')}`
const prod = { name: 'Production', branch: 'main', namespace: `${app}-prod`, value: 'https://api.production.example' }
const dev = { name: 'Development', branch: 'dev', namespace: `${app}-dev`, value: 'https://api.development.example' }
const fixtureRepo = { owner: 'deplj-acceptance', name: 'kubernetes-branch-fixture' }
const cloneURL = `https://github.com/${fixtureRepo.owner}/${fixtureRepo.name}.git`
const image = 'docker.io/nginxinc/nginx-unprivileged@sha256:b5047b9b76845eac124358373c6852377c52e4b05834a47647e955dd91cb8f1e'
const secret = randomBytes(32).toString('hex')
const browser = await chromium.launch()
const namespaces = []

try {
  git('init', '-q', '-b', 'main')
  git('config', 'user.name', 'DEEPLOi acceptance')
  git('config', 'user.email', 'acceptance@deplj.invalid')
  for (const environment of [prod, dev]) {
    if (environment === dev) git('switch', '-c', 'dev')
    await writeFile(`${fixture}/deplj.yaml`, JSON.stringify({
      apiVersion: 'deplj.io/v1alpha1',
      kind: 'Application',
      metadata: { name: app, namespace: environment.namespace },
      spec: { services: [{
        name: 'app',
        image,
        ports: [{ name: 'http', containerPort: 8080 }],
        environment: { API_URL: environment.value },
        secrets: [{ env: 'API_TOKEN', secret: 'runtime', key: 'token' }],
      }] },
    }))
    git('add', 'deplj.yaml')
    git('commit', '-qm', `Configure ${environment.name}`)
    environment.sha = git('rev-parse', 'HEAD')
    kubectl('create', 'namespace', environment.namespace)
    namespaces.push(environment.namespace)
    kubectl('-n', environment.namespace, 'create', 'secret', 'generic', 'runtime', '--from-literal=token=disposable-value')
  }

  const page = await browser.newPage({ baseURL: url.origin, viewport: { width: 390, height: 820 } })
  const client = page.request
  assert.equal((await (await client.get('/api/bootstrap')).json()).configured, false, 'Use a fresh control plane')
  const setup = await client.post('/api/setup', { data: {
    setup_token: (await readFile(tokenFile, 'utf8')).trim(),
    username: 'acceptance-owner',
    password: 'acceptance-only correct horse battery staple',
    public_url: url.origin,
    host_address: '127.0.0.1',
  } })
  assert.ok(setup.ok())
  const headers = { 'x-csrf-token': (await setup.json()).csrf_token }
  async function api(path, method = 'GET', data) {
    const result = await client.fetch(`/api${path}`, { method, headers, data })
    assert.ok(result.ok(), `${method} ${path} returned ${result.status()}: ${await result.text()}`)
    return result.status() === 204 ? undefined : result.json()
  }
  const address = process.env.DEPLJ_BRANCH_K3S_ADDRESS || docker('port', lab, '6443/tcp')
  const kubeconfig = docker('exec', lab, 'cat', '/etc/rancher/k3s/k3s.yaml').replace('https://127.0.0.1:6443', `https://${address}`)
  const cluster = await api('/clusters', 'POST', {
    name: 'Branch review k3s', provider: 'kubernetes', distribution: 'k3s', default_namespace: prod.namespace, kubeconfig,
  })
  assert.equal((await api(`/clusters/${cluster.id}/test`, 'POST')).reachable, true)
  const group = await api('/project-groups', 'POST', { name: 'ORBYTE' })
  const invalidImport = await client.post('/api/projects', { headers, data: {
    group_id: group.id,
    name: 'Branch review API',
    slug: app,
    repository: { ...fixtureRepo, clone_url: cloneURL, default_branch: 'main' },
    initial_environment: {
      name: 'Production',
      slug: 'production',
      branch_pattern: 'main',
      runtime_engine: 'kubernetes',
      cluster_id: 'missing-cluster',
      kubernetes_namespace: prod.namespace,
    },
  } })
  assert.equal(invalidImport.status(), 400)
  assert.deepEqual((await api(`/project-groups/${group.id}`)).sources, [])
  const connection = await api('/integrations', 'POST', {
    kind: 'github',
    name: 'Private acceptance connection',
    base_url: 'https://api.github.com',
    credential: 'synthetic-credential-for-the-local-fixture',
  })

  await page.goto('/clusters')
  await expect(page.getByRole('heading', { name: 'Kubernetes', exact: true })).toBeVisible()
  await page.goto(`/projects/groups/${group.id}`)
  await page.getByRole('link', { name: 'Add repository' }).click()
  await page.getByLabel('Source name').fill('Branch review API')
  await page.getByLabel('Source slug').fill(app)
  await page.getByLabel('GitHub owner').fill(fixtureRepo.owner)
  await page.getByLabel('Repository', { exact: true }).fill(fixtureRepo.name)
  await page.getByLabel('Private repository', { exact: true }).check()
  await page.getByRole('button', { name: /^GitHub connection/ }).click()
  await page.getByRole('option', { name: 'Private acceptance connection' }).getByRole('button').click()
  await page.getByRole('button', { name: 'Continue' }).click()
  await page.getByRole('radio', { name: /^Kubernetes/ }).click()
  await page.getByRole('button', { name: 'Continue' }).click()
  await expect(page.getByLabel('Branch', { exact: true })).toHaveValue('main')
  await expect(page.getByRole('button', { name: 'Kubernetes cluster Branch review k3s' })).toBeVisible()
  await page.getByLabel('Dedicated namespace').fill(prod.namespace)
  await page.getByRole('button', { name: 'Continue' }).click()
  await page.getByRole('button', { name: 'Import source' }).click()
  const firstPlan = page.getByRole('dialog', { name: 'Plan and apply an application' })
  await expect(firstPlan.getByLabel('deplj.yaml')).toHaveValue(new RegExp(`namespace: ${prod.namespace}\\b`))

  const groupDetail = await api(`/project-groups/${group.id}`)
  const [source] = groupDetail.sources
  prod.id = groupDetail.environments.find(({ name }) => name === prod.name).id
  assert.equal(new URL(page.url()).searchParams.get('environment'), prod.id)
  assert.equal(source.source_strategy, null)
  const repository = (await api(`/projects/${source.id}`)).repository
  assert.equal(repository.private, true)
  assert.equal(repository.integration_id, connection.id)
  await page.goto(`/projects/${source.id}/environments`)
  await page.getByRole('button', { name: 'Add environment' }).click()
  const add = page.getByRole('dialog', { name: 'Add environment' })
  await expect(add.getByLabel('Branch', { exact: true })).toHaveValue('dev')
  await expect(add.getByRole('button', { name: 'Kubernetes cluster Branch review k3s' })).toBeVisible()
  await add.getByLabel('Dedicated namespace').fill(dev.namespace)
  await add.getByRole('button', { name: 'Add environment' }).click()
  await expect(add).toBeHidden()
  const environments = (await api(`/projects/${source.id}/environments`)).items
  const created = environments.find(({ name }) => name === dev.name)
  assert.equal(created.kubernetes_namespace, dev.namespace)
  assert.equal(created.runtime_engine, 'kubernetes')
  dev.id = created.id
  await page.goto(`/projects/groups/${group.id}`)
  await page.getByRole('button', { name: 'Project variables', exact: true }).click()
  await page.getByRole('button', { name: 'Runtime Docker / Compose' }).click()
  await page.getByRole('option', { name: 'Kubernetes', exact: true }).getByRole('button').click()
  await page.getByLabel('Scoped variable name').fill('PROJECT_MODE')
  await page.getByLabel('Scoped variable value').fill('before-import')
  await page.getByRole('button', { name: 'Save scoped variable' }).click()
  await expect(page.getByText('Variable saved.', { exact: true })).toBeVisible()
  const projectScope = `/kubernetes-variable-scopes/project-group/${group.id}`
  const sourceScope = `/kubernetes-variable-scopes/project/${source.id}`
  await page.getByRole('button', { name: 'Import .env' }).click()
  await page.getByLabel('.env contents').fill('PROJECT_MODE=production-default\nFEATURE_FLAG="enabled"')
  await expect(page.getByText('1 new, 1 to replace')).toBeVisible()
  await page.getByRole('button', { name: 'Import variables' }).click()
  await expect(page.getByText('Imported 2 variables.', { exact: true })).toBeVisible()
  await api(`${projectScope}?branch=refs%2Fheads%2Fdev`, 'PUT', { items: [{ name: 'PROJECT_MODE', value: 'development-project' }] })
  await api(`${sourceScope}/PROJECT_MODE?branch=dev`, 'PUT', { kind: 'plain', value: 'development-source' })
  await api(`${projectScope}/API_URL`, 'PUT', { kind: 'plain', value: 'overridden-by-deplj-yaml' })
  await api(`${projectScope}/SHARED_TOKEN`, 'PUT', { kind: 'secret', secret: 'runtime', key: 'token' })
  const rejectedImport = await client.put(`/api${projectScope}`, { headers, data: { items: [
    { name: 'FEATURE_FLAG', value: 'should-rollback' },
    { name: 'SHARED_TOKEN', value: 'should-not-replace-reference' },
  ] } })
  assert.equal(rejectedImport.status(), 409)
  const savedVariables = (await api(projectScope)).items
  assert.equal(savedVariables.find((item) => item.runtime_name === 'FEATURE_FLAG').binding.value, 'enabled')
  assert.equal(savedVariables.find((item) => item.runtime_name === 'SHARED_TOKEN').binding.kind, 'secret')
  await page.goto(`/projects/${source.id}/settings`)
  const settings = page.getByRole('heading', { name: 'GitHub push webhook' })
  await expect(settings).toBeVisible()
  await expect(page.getByLabel('Payload URL')).toHaveValue(`${url.origin}/api/webhooks/github/${source.id}`)
  await page.getByLabel('Webhook secret', { exact: true }).fill(secret)
  await page.getByRole('button', { name: 'Save webhook secret' }).click()
  await expect(page.getByText('Webhook secret saved.', { exact: true })).toBeVisible()
  await expect(page.getByLabel('Webhook secret', { exact: true })).toHaveValue('')
  async function webhook(branch, sha) {
    const data = JSON.stringify({ ref: `refs/heads/${branch}`, after: sha, repository: {
      full_name: `${fixtureRepo.owner}/${fixtureRepo.name}`,
    } })
    return client.post(`/api/webhooks/github/${source.id}`, { data, headers: {
      'x-github-event': 'push',
      'x-github-delivery': randomUUID(),
      'x-hub-signature-256': `sha256=${createHmac('sha256', secret).update(data).digest('hex')}`,
    } })
  }

  const list = async (environment) => (await api(`/environments/${environment.id}/branch-reviews`)).items
  assert.equal((await webhook('untracked', dev.sha)).status(), 202)
  assert.equal((await webhook(prod.branch, prod.sha)).status(), 202)
  assert.equal((await webhook(prod.branch, prod.sha)).status(), 202)
  assert.equal((await list(prod)).length, 1)
  assert.equal((await list(dev)).length, 0)
  assert.equal((await api(`/clusters/${cluster.id}/applications`)).items.length, 0)
  assert.equal(kubectl('get', 'deployments', '-n', prod.namespace, '-o', 'name'), '')

  await page.goto(`/projects/groups/${group.id}`)
  const development = page.getByRole('article').filter({ has: page.getByRole('heading', { name: 'Development · Branch review API' }) })
  await development.getByRole('link', { name: 'Review deployment' }).click()
  const planner = page.getByRole('dialog', { name: 'Plan and apply an application' })
  await planner.getByRole('button', { name: 'Prepare branch' }).click()
  await planner.getByRole('button', { name: 'Review commit' }).click({ timeout: 45_000 })
  await expect(planner.getByLabel('deplj.yaml')).toHaveValue(new RegExp(dev.value.replaceAll('.', '\\.')))
  await expect(planner.getByLabel('deplj.yaml')).toHaveAttribute('readonly', '')
  assert.equal(kubectl('get', 'deployments', '-n', dev.namespace, '-o', 'name'), '')
  const devReview = (await list(dev))[0]
  assert.equal(devReview.commit_sha, dev.sha)
  assert.equal((await client.get(`/api/environments/${prod.id}/branch-reviews/${devReview.id}`)).status(), 409)
  await expect(planner.getByText('Source branch', { exact: true })).toBeVisible()
  const applyPath = `/clusters/${cluster.id}/applications/apply`
  const manual = { environment_id: dev.id, manifest: await readFile(`${fixture}/deplj.yaml`, 'utf8') }
  const manualPlan = await api('/applications/plan', 'POST', manual)
  assert.equal(manualPlan.inherited_variables.app.PROJECT_MODE, 'project_branch')
  assert.equal(manualPlan.inherited_variables.app.API_URL, undefined)
  assert.ok(manualPlan.manifest_yaml.includes('development-source'))
  await api(`${sourceScope}/PROJECT_MODE?branch=dev`, 'DELETE')
  const refreshedPlan = await api('/applications/plan', 'POST', manual)
  assert.equal(refreshedPlan.inherited_variables.app.PROJECT_MODE, 'group_branch')
  assert.ok(refreshedPlan.manifest_yaml.includes('development-project'))
  assert.equal((await client.post(`/api${applyPath}`, { headers, data: {
    ...manual, plan_hash: manualPlan.manifest_hash,
  } })).status(), 409)
  await planner.getByRole('button', { name: 'Apply to cluster' }).click()
  await expect(planner.getByText('Application queued', { exact: true })).toBeVisible()

  const [prodReview] = await list(prod)
  assert.equal(prodReview.status, 'succeeded', prodReview.error_message)
  assert.equal(prodReview.commit_sha, prod.sha)
  const prodPlan = await api(`/environments/${prod.id}/branch-reviews/${prodReview.id}`)
  assert.ok(prodPlan.manifest.includes(prod.value))
  assert.ok(!prodPlan.manifest.includes(dev.value))
  assert.ok(!prodPlan.manifest.includes('disposable-value'))
  assert.ok(!prodPlan.plan.manifest_yaml.includes('disposable-value'))
  assert.equal((await client.post(`/api${applyPath}`, { headers, data: {
    environment_id: prod.id, branch_review_id: devReview.id,
  } })).status(), 409)
  await api(applyPath, 'POST', { environment_id: prod.id, branch_review_id: prodReview.id })
  for (let attempt = 0; attempt < 90; attempt += 1) {
    const { items } = await api(`/clusters/${cluster.id}/applications`)
    assert.ok(items.every((item) => item.status !== 'failed'), JSON.stringify(items.map(({ last_error }) => last_error)))
    if (items.length === 2 && items.every((item) => item.status === 'ready')) {
      for (const environment of [prod, dev]) {
        assert.equal(items.find((item) => item.environment_id === environment.id).commit_sha, environment.sha)
        const deployment = JSON.parse(kubectl('get', 'deployment', `${app}-app`, '-n', environment.namespace, '-o', 'json'))
        const vars = deployment.spec.template.spec.containers[0].env
        assert.equal(vars.find((entry) => entry.name === 'API_URL').value, environment.value)
        assert.deepEqual(vars.find((entry) => entry.name === 'API_TOKEN').valueFrom.secretKeyRef, { name: 'runtime', key: 'token' })
        assert.deepEqual(vars.find((entry) => entry.name === 'SHARED_TOKEN').valueFrom.secretKeyRef, { name: 'runtime', key: 'token' })
        const pod = kubectl('get', 'pods', '-n', environment.namespace, '-l', 'app.kubernetes.io/component=app', '-o', 'jsonpath={.items[0].metadata.name}')
        const expectedMode = environment === dev ? 'development-source' : 'production-default'
        assert.equal(kubectl('exec', '-n', environment.namespace, pod, '--', 'printenv', 'PROJECT_MODE'), expectedMode)
        assert.equal(kubectl('exec', '-n', environment.namespace, pod, '--', 'printenv', 'FEATURE_FLAG'), 'enabled')
        assert.equal(kubectl('exec', '-n', environment.namespace, pod, '--', 'sh', '-c', 'test "$SHARED_TOKEN" = disposable-value'), '')
      }
      break
    }
    assert.ok(attempt < 89, 'Both applications should reach Ready')
    await setTimeout(1000)
  }
  assert.equal((await client.post(`/api${applyPath}`, { headers, data: { manifest: manual.manifest } })).status(), 409)
  const manualApply = await api(applyPath, 'POST', { ...manual, plan_hash: refreshedPlan.manifest_hash })
  await expect.poll(async () => {
    const application = (await api(`/clusters/${cluster.id}/applications`)).items.find((item) => item.environment_id === dev.id)
    return application?.job_id === manualApply.job_id ? application.status : null
  }, { timeout: 90_000 }).toBe('ready')
  const devPods = JSON.parse(kubectl('get', 'pods', '-n', dev.namespace, '-l', 'app.kubernetes.io/component=app', '-o', 'json'))
  const currentPod = devPods.items.find((pod) => !pod.metadata.deletionTimestamp)
  assert.equal(kubectl('exec', '-n', dev.namespace, currentPod.metadata.name, '--', 'printenv', 'PROJECT_MODE'), 'development-project')
  await api(`/environments/${dev.id}/branch`, 'PUT', { branch_pattern: 'develop' })
  assert.equal((await list(dev)).length, 0)
  assert.equal((await client.post(`/api${applyPath}`, { headers, data: {
    environment_id: dev.id, branch_review_id: devReview.id,
  } })).status(), 409)
  console.log('Kubernetes pods received the reviewed project and branch variables. Component overrides won, a stale manual plan was rejected, and the prepared Git review held its original values.')
} finally {
  await browser.close()
  for (const namespace of namespaces) kubectl('delete', 'namespace', namespace, '--ignore-not-found', '--wait=false')
}
