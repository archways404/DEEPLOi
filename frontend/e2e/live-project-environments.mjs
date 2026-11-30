import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import { chromium, expect } from '@playwright/test'

const url = new URL(process.env.DEPLJ_ACCEPTANCE_BASE_URL || 'http://127.0.0.1:18749')
assert.ok(['127.0.0.1', 'localhost', '[::1]'].includes(url.hostname), 'Use a loopback acceptance instance')
const tokenFile = process.env.DEPLJ_PROJECT_SETUP_TOKEN_FILE
assert.ok(tokenFile, 'Set DEPLJ_PROJECT_SETUP_TOKEN_FILE for a fresh disposable control plane')
const browser = await chromium.launch()

try {
  const page = await browser.newPage({ baseURL: url.origin, viewport: { width: 390, height: 820 } })
  const api = page.request
  const bootstrap = await (await api.get('/api/bootstrap')).json()
  assert.equal(bootstrap.configured, false, 'This check requires a fresh control plane')
  const setup = await api.post('/api/setup', { data: {
    setup_token: (await readFile(tokenFile, 'utf8')).trim(),
    username: 'acceptance-owner',
    password: 'acceptance-only correct horse battery staple',
    public_url: url.origin,
    host_address: '127.0.0.1',
  } })
  assert.ok(setup.ok(), `Set up the temporary control plane (HTTP ${setup.status()})`)
  const { csrf_token: csrf } = await setup.json()
  const headers = { 'x-csrf-token': csrf }

  await page.goto('/dashboard')
  await expect(page.getByRole('heading', { name: 'Overview', exact: true })).toBeVisible()
  await page.getByRole('link', { name: 'Create project' }).click()
  const create = page.getByRole('dialog', { name: 'Create project' })
  await create.getByLabel('Project name').fill('ORBYTE')
  await create.getByRole('button', { name: 'Create project' }).click()
  await expect(page.getByRole('heading', { name: 'ORBYTE' })).toBeVisible()
  const groupPath = new URL(page.url()).pathname
  await page.getByRole('link', { name: 'Add repository' }).click()
  await page.getByLabel('Source name').fill('API')
  await page.getByLabel('GitHub owner').fill('example')
  await page.getByLabel('Repository', { exact: true }).fill('orbyte-api')
  await page.getByRole('button', { name: 'Continue' }).click()
  await page.getByRole('button', { name: 'Continue' }).click()
  await expect(page.getByLabel('Branch', { exact: true })).toHaveValue('main')
  await page.getByRole('button', { name: 'Continue' }).click()
  await page.getByRole('button', { name: 'Import source' }).click()
  await expect(page).toHaveURL(/\/projects\/[^/]+\/environments$/)
  await page.getByRole('button', { name: 'Add environment' }).click()
  const addEnvironment = page.getByRole('dialog', { name: 'Add environment' })
  await expect(addEnvironment.getByLabel('Branch', { exact: true })).toHaveValue('dev')
  await addEnvironment.getByRole('button', { name: 'Add environment' }).click()
  await expect(addEnvironment).toBeHidden()

  await page.goto(groupPath)
  await expect(page.getByRole('link', { name: 'API', exact: true })).toBeVisible()
  const development = page.getByRole('article').filter({ has: page.getByRole('heading', { name: 'Development · API' }) })
  const production = page.getByRole('article').filter({ has: page.getByRole('heading', { name: 'Production · API' }) })
  await development.getByRole('link', { name: 'Branch settings' }).click()
  const branch = page.getByRole('dialog', { name: 'Development branch' })
  await branch.getByLabel('Branch').fill('develop')
  await branch.getByRole('button', { name: 'Save branch' }).click()
  await expect(branch).toBeHidden()
  await page.goto(groupPath)
  await expect(development.getByText('develop', { exact: true })).toBeVisible()
  await expect(production.getByText('main', { exact: true })).toBeVisible()

  const cases = [
    { card: development, name: 'Development', value: 'https://dev.orbyte.example' },
    { card: production, name: 'Production', value: 'https://orbyte.example' },
  ]
  for (const { card, name, value } of cases) {
    await card.getByRole('link', { name: 'Variables' }).click()
    await expect(page.getByRole('heading', { name: `${name} variables` })).toBeVisible()
    await page.getByLabel('Variable name').fill('API_URL')
    await page.getByLabel('Value', { exact: true }).fill(value)
    await page.getByRole('button', { name: 'Save variable' }).click()
    await expect(page.getByRole('status').getByText(`API_URL saved for ${name}.`)).toBeVisible()
    await expect(page.getByLabel('Value', { exact: true })).toHaveValue('')
    await page.goto(groupPath)
  }

  const group = await (await api.get(`/api${groupPath.replace('/projects/groups/', '/project-groups/')}`)).json()
  const environments = Object.fromEntries(group.environments.map(({ id, name }) => [name, id]))
  async function variables(name) {
    const response = await api.get(`/api/environments/${environments[name]}/secrets`)
    assert.ok(response.ok())
    const body = await response.text()
    for (const { value } of cases) assert.ok(!body.includes(value))
    const { items } = JSON.parse(body)
    assert.equal(items.length, 1)
    assert.equal(items[0].runtime_name, 'API_URL')
    return items[0].secret_id
  }
  const developmentVersion = await variables('Development')
  const productionVersion = await variables('Production')
  assert.notEqual(developmentVersion, productionVersion)
  const replace = await api.put(`/api/environments/${environments.Development}/variables/API_URL`, {
    headers, data: { value: 'https://next.orbyte.example' },
  })
  assert.ok(replace.ok())
  assert.notEqual(await variables('Development'), developmentVersion)
  assert.equal(await variables('Production'), productionVersion)
  assert.deepEqual((await (await api.get('/api/secrets')).json()).items, [])
  await page.goto('/dashboard')
  await expect(page.getByRole('link', { name: /ORBYTE/ })).toBeVisible()
  console.log('Project creation, repository import, branch mapping, and environment variable isolation passed')
} finally {
  await browser.close()
}
