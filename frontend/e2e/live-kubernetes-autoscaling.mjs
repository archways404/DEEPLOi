import assert from 'node:assert/strict'
import { awaitValue, namespaceManifest, runWorkloadLab, submitKubernetesPlan, workloadImage } from './workload-acceptance-lab.mjs'

await runWorkloadLab(async ({ owner, kubectl, watchJob, clusterId }) => {
  const namespace = 'autoscaling-acceptance'
  const application = 'autoscaling-fixture'
  const target = `${application}-target`
  const control = `${application}-control`
  const loadFile = '/tmp/deplj-acceptance-load'
  const deploy = (name) => JSON.parse(kubectl('get', '-n', namespace, `deployment/${name}`, '-o', 'json'))
  const overview = () => owner('GET', `/clusters/${clusterId}/overview?namespace=${namespace}`)
  const metricAvailability = async () => (await overview()).capabilities.resource_metrics

  kubectl('create', 'namespace', namespace)
  await awaitValue(metricAvailability, true, 180_000)
  const services = ['target', 'control'].map((name) => ({
    name, image: workloadImage,
    scaling: { mode: 'automatic', minReplicas: 1, maxReplicas: 3, cpuUtilization: 50 },
    resources: { requests: { cpu: '200m' }, limits: { cpu: '600m' } },
  }))
  const manifest = namespaceManifest(application, namespace, services)
  const { job_id: job } = await submitKubernetesPlan(owner, clusterId, manifest)
  await watchJob(job)
  const hpa = (name) => JSON.parse(kubectl('get', '-n', namespace, `hpa/${name}`, '-o', 'json'))
  const controlStayedAtOne = () => {
    assert.equal(deploy(control).spec.replicas, 1, 'The independent control component must stay at one replica')
    assert.ok(hpa(control).status.desiredReplicas <= 1, 'The control HPA must not scale in response to target load')
  }
  await awaitValue(() => deploy(target).status.readyReplicas, 1)
  await awaitValue(() => deploy(control).status.readyReplicas, 1)
  await awaitValue(() => hpa(control).status.desiredReplicas, 1)
  const targetPod = kubectl('get', 'pods', '-n', namespace, '-l', 'app.kubernetes.io/component=target',
    '-o', 'jsonpath={.items[0].metadata.name}').trim()
  assert.ok(targetPod)
  // Run bounded load on the original target replica only. A flag gives the
  // second exec call an explicit stop condition, even if a check fails.
  kubectl('exec', '-n', namespace, targetPod, '--', 'sh', '-c',
    `touch ${loadFile}; (while test -e ${loadFile}; do :; done) </dev/null >/dev/null 2>&1 &`)
  try {
    await awaitValue(() => {
      controlStayedAtOne()
      return deploy(target).status.readyReplicas
    }, 3, 240_000)
    assert.equal(hpa(target).status.desiredReplicas, 3)
    console.log('Sustained CPU load raised only the target component from one to three ready replicas.')
  } finally {
    kubectl('exec', '-n', namespace, targetPod, '--', 'rm', '-f', loadFile)
  }
  const stabilization = hpa(target).spec.behavior.scaleDown.stabilizationWindowSeconds
  console.log(`Waiting for the deployed ${stabilization}-second scale-down stabilization window.`)
  await awaitValue(() => {
    controlStayedAtOne()
    return deploy(target).status.readyReplicas
  }, 1, (stabilization + 180) * 1000)
  assert.equal(hpa(target).status.desiredReplicas, 1)
  console.log('With the load removed, the target returned to its minimum and the control stayed at one replica.')

  const metricsReplicas = Number(kubectl('get', '-n', 'kube-system', 'deployment/metrics-server', '-o', 'jsonpath={.spec.replicas}'))
  assert.ok(metricsReplicas > 0, 'The disposable cluster must have Metrics Server running')
  kubectl('scale', '-n', 'kube-system', 'deployment/metrics-server', '--replicas=0')
  try {
    await awaitValue(metricAvailability, false)
    const observed = await overview()
    assert.equal(observed.capabilities.fixed_scaling, true)
    assert.equal(observed.capabilities.automatic_scaling, false)
    assert.match(observed.capabilities.detail, /resource metrics API is unavailable/)
    assert.equal(deploy(target).status.readyReplicas, 1)
    controlStayedAtOne()
    console.log('With Metrics Server stopped, DEEPLOi reported metrics and automatic scaling as unavailable while observing ready workloads.')
  } finally {
    kubectl('scale', '-n', 'kube-system', 'deployment/metrics-server', `--replicas=${metricsReplicas}`)
  }
  await awaitValue(metricAvailability, true, 180_000)
  console.log('DEEPLOi detected resource metrics again after Metrics Server recovered.')
}, { withDocker: false })
