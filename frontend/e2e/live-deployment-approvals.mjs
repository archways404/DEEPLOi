import assert from 'node:assert/strict'
import { randomBytes } from 'node:crypto'
import { awaitValue, namespaceManifest, runWorkloadLab, submitKubernetesPlan, workloadImage } from './workload-acceptance-lab.mjs'

await runWorkloadLab(async ({ owner, contexts, kubectl, compose, sql, restart, watchJob, clusterId }) => {
  const { id: group } = await owner('POST', '/project-groups', { name: 'Deployment approval acceptance' }, 201)
  const projectPath = `/project-groups/${group}`
  const createMember = async (username, role) => {
    const { token } = await owner('POST', `${projectPath}/access`, { username, role }, 201)
    const account = await contexts()
    const password = randomBytes(24).toString('hex')
    await account('POST', '/auth/accept-invitation', { token, password })
    await account('POST', '/auth/login', { username, password })
    return account
  }
  const reviewer = await createMember('acceptance-admin', 'admin')
  const operator = await createMember('acceptance-operator', 'operator')

  const project = await owner('POST', '/projects', {
    name: 'Approval fixture',
    slug: 'approval-fixture',
    group_id: group,
    repository: {
      provider: 'oci', owner: 'registry', name: workloadImage.split('@')[0],
      clone_url: `oci://${workloadImage}`, default_branch: 'digest',
    },
    source_strategy: { kind: 'image', image: workloadImage, runtime_port: 8080 },
    initial_environment: {
      name: 'Docker production', slug: 'production', branch_pattern: 'image',
      trigger_mode: 'manual', auto_deploy: true, approval_required: false, health_path: '/',
    },
  }, 201)
  const dockerEnv = project.initial_environment_id
  await owner('PUT', `${projectPath}/environments/${dockerEnv}/approval-rule`, { required_reviewers: 1 }, 204)
  const { id: release } = await owner('POST', `/projects/${project.id}/releases`, {
    environment_id: dockerEnv, commit_sha: workloadImage.split('@sha256:')[1],
  }, 202)
  const releaseStatus = async () => {
    const { release: state } = await owner('GET', `/releases/${release}`)
    assert.notEqual(state.status, 'failed', state.error_message ?? 'The release failed')
    return state.status
  }
  await awaitValue(releaseStatus, 'ready', 180_000)

  const releasePath = `${projectPath}/releases/${release}`
  const currentRound = async () => {
    const group = await owner('GET', projectPath)
    return group.recent_releases.find((item) => item.id === release).policy_revision
  }
  const approveRelease = async () => reviewer('POST', `${releasePath}/approval`, { policy_revision: await currentRound() })
  const promoteRelease = (status) => operator('POST', `${releasePath}/promote`, undefined, status)
  await promoteRelease(409)
  await operator('POST', `${releasePath}/reject-approval`, { policy_revision: await currentRound(), reason: 'Wrong role' }, 403)

  // Keep the worker's real queue intact, but defer claiming jobs until after
  // rejection, expiry, or restart can be exercised deterministically.
  const hold = () => sql(`CREATE TRIGGER acceptance_hold AFTER INSERT ON jobs
    WHEN NEW.job_type IN ('release.promote','cluster.application.apply')
    BEGIN UPDATE jobs SET next_retry_at='2099-01-01T00:00:00Z' WHERE id=NEW.id; END`)
  const releaseJob = (id) => sql('UPDATE jobs SET next_retry_at=NULL WHERE id=?', id)
  hold()
  await approveRelease()
  const promotion = await promoteRelease(202)
  await reviewer('POST', `${releasePath}/reject-approval`, {
    policy_revision: await currentRound(), reason: 'Acceptance veto before traffic switches',
  }, 204)
  await restart()
  releaseJob(promotion.job_id)
  await watchJob(promotion.job_id)
  assert.equal(await releaseStatus(), 'ready')
  await promoteRelease(409)
  await owner('POST', `${releasePath}/renew-approval`, undefined, 204)
  await promoteRelease(409)
  await approveRelease()
  const freshPromotion = await promoteRelease(202)
  releaseJob(freshPromotion.job_id)
  await watchJob(freshPromotion.job_id)
  assert.equal(await releaseStatus(), 'active')
  const ports = compose('exec', '-T', 'deplj', 'docker', 'port', `deplj-${release.replaceAll('-', '')}`, '8080/tcp')
  const port = ports.trim().match(/0\.0\.0\.0:(\d+)/)?.[1]
  assert.ok(port, 'The real Docker workload must have a port lease on the disposable Docker host')
  assert.match(compose('exec', '-T', 'deplj', 'curl', '--fail', '--silent', `http://docker:${port}/`), /Welcome to nginx/)
  console.log('Docker: a rejected queued promotion was held after restart. Fresh approval activated the reachable workload.')

  const namespace = 'approval-acceptance'
  kubectl('create', 'namespace', namespace)
  const { id: kubeEnv } = await owner('POST', `/projects/${project.id}/environments`, {
    name: 'Kubernetes production', slug: 'kubernetes', branch_pattern: 'main', runtime_engine: 'kubernetes',
    cluster_id: clusterId, kubernetes_namespace: namespace,
  }, 201)
  await owner('PUT', `${projectPath}/environments/${kubeEnv}/approval-rule`, {
    required_reviewers: 1, approval_expiry_hours: 1,
  }, 204)
  const deployment = 'deployment/approval-fixture-web'
  const manifest = namespaceManifest('approval-fixture', namespace, [{ name: 'web', image: workloadImage }])
  const submit = () => submitKubernetesPlan(owner, clusterId, manifest, kubeEnv)
  const kubePath = (plan) => `${projectPath}/kubernetes-approvals/${plan.approval_id}`
  const apply = (plan, status) => operator('POST', `${kubePath(plan)}/apply`, undefined, status)
  const approve = (plan) => reviewer('POST', `${kubePath(plan)}/approve`, undefined, 204)
  const assertAbsent = () => assert.equal(kubectl('get', '-n', namespace, deployment, '--ignore-not-found', '-o', 'name').trim(), '')
  const rejected = await submit()
  assert.equal(rejected.status, 'awaiting_approval')
  await apply(rejected, 409)
  await reviewer('POST', `${kubePath(rejected)}/reject`, { reason: 'Acceptance veto for the Kubernetes plan' }, 204)
  await apply(rejected, 409)
  assertAbsent()

  const expiring = await submit()
  assert.notEqual(expiring.approval_id, rejected.approval_id)
  await approve(expiring)
  const expiringJob = await apply(expiring, 202)
  sql("UPDATE kubernetes_deployment_requests SET created_at=datetime('now','-2 hours') WHERE id=?", expiring.approval_id)
  await restart()
  releaseJob(expiringJob.job_id)
  await watchJob(expiringJob.job_id)
  const application = async () => (await owner('GET', `/clusters/${clusterId}/applications`)).items.find((item) => item.application === 'approval-fixture')
  assert.equal((await application()).status, 'approval_blocked')
  assertAbsent()

  const fresh = await submit()
  assert.notEqual(fresh.approval_id, expiring.approval_id)
  await apply(fresh, 409)
  await approve(fresh)
  sql('DROP TRIGGER acceptance_hold')
  const applied = await apply(fresh, 202)
  await watchJob(applied.job_id)
  assert.equal((await application()).status, 'ready')
  assert.equal(kubectl('get', '-n', namespace, deployment, '-o', 'jsonpath={.status.readyReplicas}').trim(), '1')
  console.log('Kubernetes: rejection and queued expiry kept the namespace clear. A fresh approved plan created a ready replica.')

  const history = (await operator('GET', `${projectPath}/approval-history`)).items
  assert.ok(history.some((event) => event.action === 'deployment_approval.reject' && event.actor === 'acceptance-admin'))
  assert.ok(history.some((event) => event.action === 'kubernetes_approval.reject' && event.actor === 'acceptance-admin'))
  const rejectionEvents = ['deployment.docker.rejected', 'deployment.kubernetes.rejected']
  await awaitValue(async () => (await owner('GET', '/notifications')).items
    .filter((item) => rejectionEvents.includes(item.event))
    .filter((item) => item.path === `/projects/groups/${group}#approval-history-panel`)
    .filter((item) => !process.env.DEPLJ_ACCEPTANCE_WEBHOOK_URL || item.status === 'delivered')
    .map((item) => item.event).sort(), rejectionEvents, 45_000)
  console.log(process.env.DEPLJ_ACCEPTANCE_WEBHOOK_URL
    ? 'Both rejection webhooks were acknowledged by the configured receiver.'
    : 'Both rejection alerts were recorded for the disposable receiver fixture.')
})
