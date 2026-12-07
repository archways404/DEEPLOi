const FLOW_LANES = [
  ['entry', 'Entry'],
  ['network', 'Services'],
  ['workload', 'Workloads'],
  ['runtime', 'Running units'],
  ['data', 'Config and storage'],
  ['infrastructure', 'Cluster'],
]

export function buildTopologyLayout(nodes, grouping = 'flow') {
  const groups = grouping === 'namespace' ? [...new Set(nodes.map((node) => node.namespace))].sort().map((name) => [name, name]) : FLOW_LANES.filter(([key]) => nodes.some((node) => node.lane === key))
  const columnWidth = 260
  const startX = 30
  const startY = 62
  const rowHeight = 102
  const positioned = []
  const groupBoxes = []
  let maxRows = 1
  groups.forEach(([key, label], column) => {
    const groupNodes = nodes.filter((node) => grouping === 'namespace' ? node.namespace === key : node.lane === key).sort((left, right) => `${left.namespace}/${left.name}`.localeCompare(`${right.namespace}/${right.name}`))
    maxRows = Math.max(maxRows, groupNodes.length)
    groupBoxes.push({ key, label, x: startX + column * columnWidth - 14, width: 248 })
    groupNodes.forEach((node, row) => positioned.push({ ...node, x: startX + column * columnWidth, y: startY + row * rowHeight }))
  })
  return { nodes: positioned, groups: groupBoxes, width: Math.max(760, startX * 2 + groups.length * columnWidth), height: Math.max(580, startY + maxRows * rowHeight + 36) }
}

export function traceIngress(topology, ingressId) {
  const nodes = new Map((topology?.nodes || []).map((node) => [node.id, node]))
  const ingress = nodes.get(ingressId)
  if (ingress?.kind !== 'Ingress') return []
  const downstream = new Map()
  for (const { source, target, relationship } of topology.edges || []) {
    const from = nodes.get(source)
    const to = nodes.get(target)
    if (!from || !to || from.namespace !== ingress.namespace || to.namespace !== ingress.namespace) continue
    const routes = relationship === 'routes' && (
      (from.kind === 'Ingress' && to.kind === 'Service') ||
      (from.kind === 'Service' && (to.lane === 'workload' || to.kind === 'Pod'))
    )
    const owns = relationship === 'owns' && from.lane === 'workload' && to.kind === 'Pod'
    if (routes || owns) {
      if (!downstream.has(source)) downstream.set(source, new Set())
      downstream.get(source).add(target)
    }
  }
  function paths(id) {
    const targets = downstream.get(id)
    return targets?.size ? [...targets].flatMap((target) => paths(target).map((path) => [nodes.get(id), ...path])) : [[nodes.get(id)]]
  }
  const attention = (path) => path.filter((node) => node.status !== 'healthy').length
  return paths(ingressId).sort((a, b) => attention(b) - attention(a))
}
