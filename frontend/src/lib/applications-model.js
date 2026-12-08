const activeStates = new Set(['active', 'ready', 'running', 'connected', 'healthy', 'succeeded'])
const attentionStates = new Set(['failed', 'error', 'warning', 'critical', 'unhealthy', 'drifted', 'manual_action_required', 'retrying'])

export function buildApplicationInventory({ projects = [], deployments = [], routes = [], clusterApplications = [], discoveredWorkloads = [] }) {
  const projectItems = projects.map((project) => {
    const projectDeployments = deployments
      .filter((deployment) => deployment.project_id === project.id)
      .sort(compareDeployments)
    const deployment = projectDeployments[0]
    const projectRoutes = routes.filter((route) => route.project_name === project.name)
    const runtime = deployment?.engine === 'kubernetes' ? 'kubernetes' : 'docker'
    return {
      id: `project:${project.id}`,
      sourceId: project.id,
      kind: 'project',
      name: project.name,
      description: project.description || `${project.repository?.owner || ''}/${project.repository?.name || ''}`,
      source: project.repository?.owner && project.repository?.name ? `${project.repository.owner}/${project.repository.name}` : 'Repository source',
      sourceKind: project.source_strategy?.kind || 'source',
      runtime,
      runtimeName: deployment?.runtime_name || (runtime === 'docker' ? 'Docker target not deployed' : 'Kubernetes target not deployed'),
      status: deployment?.status || project.last_release_status || project.status || 'configured',
      environment: deployment?.environment_name || `${project.environment_count || 0} environments`,
      serviceCount: deployment?.service_count || 0,
      routeCount: projectRoutes.length,
      routes: projectRoutes,
      updatedAt: deployment?.updated_at || project.updated_at,
      deployment,
      href: `/projects/${project.id}`,
    }
  })

  const runtimeNames = new Set(projectItems.map((item) => item.deployment?.runtime_name).filter(Boolean))
  const managedItems = clusterApplications
    .filter(({ application }) => !runtimeNames.has(application.application))
    .map(({ application, cluster }) => ({
      id: `cluster:${application.id}`,
      sourceId: application.id,
      kind: 'managed-kubernetes',
      name: application.application,
      description: `${application.components?.length || 0} planned workloads in ${application.namespace}`,
      source: 'DEEPLOi application manifest',
      sourceKind: 'manifest',
      runtime: 'kubernetes',
      runtimeName: cluster?.name || 'Kubernetes cluster',
      status: application.status || 'queued',
      environment: application.namespace,
      serviceCount: application.components?.length || 0,
      routeCount: 0,
      routes: [],
      updatedAt: application.updated_at,
      deployment: null,
      cluster,
      href: '/clusters',
    }))

  const managedWorkloads = new Set(clusterApplications.flatMap(({ application, cluster }) => {
    const namespace = application.namespace || 'default'
    const keys = [`${cluster?.id}/${namespace}/${application.application}`]
    for (const component of application.components || []) {
      if (component?.name) keys.push(`${cluster?.id}/${namespace}/${component.name}`)
    }
    return keys
  }))
  const discoveredItems = discoveredWorkloads
    .filter(({ workload }) => !['kube-system', 'kube-public', 'kube-node-lease'].includes(workload.namespace))
    .filter(({ workload, cluster }) => !managedWorkloads.has(`${cluster?.id}/${workload.namespace}/${workload.name}`))
    .map(({ workload, cluster, observedAt }) => {
      const query = new URLSearchParams({
        cluster: cluster.id,
        namespace: workload.namespace,
        focus: `${workload.namespace}/${workload.kind}/${workload.name}`,
      })
      return {
        id: `discovered:${cluster.id}:${workload.namespace}:${workload.kind}:${workload.name}`,
        sourceId: workload.name,
        kind: 'discovered-kubernetes',
        name: workload.name,
        description: `${workload.kind} discovered from live cluster state. ${workload.ready} of ${workload.desired} replicas are ready.`,
        source: `${cluster.name} discovery`,
        sourceKind: workload.kind,
        runtime: 'kubernetes',
        runtimeName: cluster.name,
        status: workload.status || 'warning',
        environment: workload.namespace,
        serviceCount: 1,
        routeCount: 0,
        routes: [],
        updatedAt: observedAt,
        deployment: null,
        cluster,
        href: `/topology?${query.toString()}`,
      }
    })

  return [...projectItems, ...managedItems, ...discoveredItems].sort((left, right) => {
    const leftAttention = attentionStates.has(left.status) ? 1 : 0
    const rightAttention = attentionStates.has(right.status) ? 1 : 0
    if (leftAttention !== rightAttention) return rightAttention - leftAttention
    return String(right.updatedAt || '').localeCompare(String(left.updatedAt || '')) || left.name.localeCompare(right.name)
  })
}

export function summarizeApplications(items) {
  return items.reduce((summary, item) => {
    summary.total += 1
    summary[item.runtime] += 1
    if (activeStates.has(item.status)) summary.healthy += 1
    if (attentionStates.has(item.status)) summary.attention += 1
    summary.routes += item.routeCount
    summary.services += item.serviceCount
    return summary
  }, { total: 0, docker: 0, kubernetes: 0, healthy: 0, attention: 0, routes: 0, services: 0 })
}

export function filterApplications(items, search, runtime) {
  const needle = search.trim().toLowerCase()
  return items.filter((item) => {
    if (runtime !== 'all' && item.runtime !== runtime) return false
    if (!needle) return true
    return [item.name, item.description, item.source, item.environment, item.runtimeName]
      .filter(Boolean)
      .some((value) => value.toLowerCase().includes(needle))
  })
}

function compareDeployments(left, right) {
  if (left.active !== right.active) return left.active ? -1 : 1
  if (left.candidate !== right.candidate) return left.candidate ? -1 : 1
  return String(right.updated_at || right.created_at || '').localeCompare(String(left.updated_at || left.created_at || ''))
}
