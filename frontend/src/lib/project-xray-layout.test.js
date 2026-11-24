import { describe, expect, it } from 'vitest'
import { buildProjectXrayLayout } from './project-xray-layout'

describe('buildProjectXrayLayout', () => {
  it('places project resources into a stable source-to-edge flow', () => {
    const layout = buildProjectXrayLayout([
      { id: 'route', lane: 'edge', kind: 'Route', name: 'app.test' },
      { id: 'service', lane: 'runtime', kind: 'Service', name: 'web' },
      { id: 'repo', lane: 'source', kind: 'Repository', name: 'acme/web' },
      { id: 'release', lane: 'delivery', kind: 'Release', name: 'main' },
    ])
    const positions = new Map(layout.nodes.map((node) => [node.id, node.x]))
    expect(positions.get('repo')).toBeLessThan(positions.get('release'))
    expect(positions.get('release')).toBeLessThan(positions.get('service'))
    expect(positions.get('service')).toBeLessThan(positions.get('route'))
    expect(layout.groups.map((group) => group.label)).toEqual(['Source', 'Delivery', 'Runtime', 'Traffic edge'])
  })
})
