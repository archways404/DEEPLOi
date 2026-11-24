const LANES = [
  ['source', 'Source'],
  ['delivery', 'Delivery'],
  ['runtime', 'Runtime'],
  ['edge', 'Traffic edge'],
  ['dependency', 'Dependencies'],
]

export function buildProjectXrayLayout(nodes) {
  const groups = LANES.filter(([lane]) => nodes.some((node) => node.lane === lane))
  const columnWidth = 252
  const nodeWidth = 216
  const startX = 28
  const startY = 64
  const rowHeight = 102
  const positioned = []
  const groupBoxes = []
  let maxRows = 1

  groups.forEach(([lane, label], column) => {
    const laneNodes = nodes
      .filter((node) => node.lane === lane)
      .sort((left, right) => `${left.kind}/${left.name}`.localeCompare(`${right.kind}/${right.name}`))
    maxRows = Math.max(maxRows, laneNodes.length)
    groupBoxes.push({ lane, label, x: startX + column * columnWidth - 12, width: nodeWidth + 24 })
    laneNodes.forEach((node, row) => {
      positioned.push({ ...node, x: startX + column * columnWidth, y: startY + row * rowHeight })
    })
  })

  return {
    nodes: positioned,
    groups: groupBoxes,
    nodeWidth,
    width: Math.max(760, startX * 2 + groups.length * columnWidth),
    height: Math.max(520, startY + maxRows * rowHeight + 34),
  }
}
