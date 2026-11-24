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
