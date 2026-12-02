import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { randomBytes } from 'node:crypto'
import { readFile } from 'node:fs/promises'
import { chromium, expect } from '@playwright/test'

const base = new URL(process.env.DEPLJ_ACCEPTANCE_BASE_URL)
const fixture = process.env.DEPLJ_BUNDLED_ACCEPTANCE_PROJECT
const bucket = 'deplj-fixture-backups'
assert.equal(base.hostname, '127.0.0.1')
assert.match(fixture, /^deplj-bundled-check-[a-z0-9]+$/)

const docker = (...args) => execFileSync('docker', args, { encoding: 'utf8', timeout: 20_000 }).trim()
const server = docker('ps', '-q', '--filter', `label=io.deplj.backup-fixture=${fixture}`)
assert.match(server, /^[a-f0-9]+$/)
const browser = await chromium.launch()
try {
  const page = await browser.newPage({ baseURL: base.origin })
  const client = page.request
  const setup = await client.post('/api/setup', { data: {
    setup_token: (await readFile(process.env.DEPLJ_BUNDLED_ACCEPTANCE_TOKEN_FILE, 'utf8')).trim(),
    username: 'backup-owner',
    password: randomBytes(24).toString('hex'),
    public_url: base.origin,
    host_address: '127.0.0.1',
  } })
  assert.ok(setup.ok())
  const headers = { 'x-csrf-token': (await setup.json()).csrf_token }
  const created = await client.post('/api/project-groups', { headers, data: { name: 'Scheduled backup fixture' } })
  assert.equal(created.status(), 201, await created.text())
  const { id } = await created.json()
  await page.goto(`/projects/groups/${id}`)
  await page.getByRole('button', { name: 'Create k3s cluster' }).click()
  await expect(page.getByRole('button', { name: 'Connect cluster', exact: true })).toBeVisible({ timeout: 120_000 })
  const path = `/api/project-groups/${id}/bundled-k3s/backups`
  const backupView = async () => {
    const response = await client.get(path)
    assert.ok(response.ok(), await response.text())
    return response.json()
  }

  await page.getByRole('button', { name: 'Configure schedule' }).click()
  const dialog = page.getByRole('dialog', { name: 'Schedule off-host backups' })
  await dialog.getByLabel('Enable daily backups').check()
  await dialog.getByLabel('Successful backups to keep').fill('2')
  await dialog.getByRole('button', { name: 'Save schedule' }).click()
  await expect(dialog).toBeHidden()

  const backups = page.getByRole('region', { name: 'Backups', exact: true })
  await backups.getByRole('button', { name: 'Create backup', exact: true }).click()
  await expect.poll(async () => (await backupView()).items.some((item) => item.kind === 'manual'), { timeout: 90_000 }).toBe(true)
  await expect(page.getByRole('button', { name: 'Connect cluster', exact: true })).toBeEnabled({ timeout: 90_000 })

  const run = page.getByRole('button', { name: 'Run scheduled backup now' })
  const ids = []
  for (let index = 0; index < 3; index++) {
    await run.click()
    await expect.poll(async () => {
      const current = (await backupView()).schedule.latest
      return current?.phase === 'ready' && !ids.includes(current.id) ? current.id : ''
    }, { timeout: 120_000 }).not.toBe('')
    ids.push((await backupView()).schedule.latest.id)
  }
  const files = () => docker('exec', server, 'ls', `/srv/${bucket}/deplj/${id}/scheduled`).split('\n').sort()
  await expect.poll(files, { timeout: 30_000 }).toEqual(ids.slice(1).flatMap((runId) => [`${runId}.json`, `${runId}.tar.gz.age`]).sort())
  await expect.poll(async () => (await backupView()).items.length, { timeout: 30_000 }).toBe(3)
  assert.ok((await backupView()).items.some((item) => item.kind === 'manual'))
  const prefix = docker('exec', server, 'head', '-c', '21', `/srv/${bucket}/deplj/${id}/scheduled/${ids[2]}.tar.gz.age`)
  assert.equal(prefix, 'age-encryption.org/v1')

  docker('stop', server)
  await run.click()
  await expect.poll(async () => (await backupView()).schedule.latest?.error, { timeout: 120_000 }).toContain('Off-host upload failed')
  const view = await backupView()
  assert.ok(view.items.some((item) => item.id === view.schedule.latest.id))
  const issues = await (await client.get('/api/issues')).json()
  assert.ok(issues.items.some((item) => item.id === `backup:${id}`))
  console.log('Scheduled backup UI uploaded encrypted copies to S3, retained two, and alerted while preserving a failed upload locally.')
} finally {
  await browser.close()
}
