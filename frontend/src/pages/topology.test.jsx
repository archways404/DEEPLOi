import { describe, expect, it } from 'vitest'
import { buildTopologyLayout } from '../lib/topology-layout'

const nodes = [
  { id: 'prod/Ingress/app', kind: 'Ingress', name: 'app', namespace: 'prod', lane: 'entry' },
  { id: 'prod/Service/app', kind: 'Service', name: 'app', namespace: 'prod', lane: 'network' },
  { id: 'prod/Deployment/app', kind: 'Deployment', name: 'app', namespace: 'prod', lane: 'workload' },
  { id: 'system/Deployment/controller', kind: 'Deployment', name: 'controller', namespace: 'system', lane: 'workload' },
]

describe('buildTopologyLayout', () => {
  it('orders resources from entry to workload in flow mode', () => {
    const layout = buildTopologyLayout(nodes, 'flow')
    const ingress = layout.nodes.find((node) => node.kind === 'Ingress')
    const service = layout.nodes.find((node) => node.kind === 'Service')
    const deployment = layout.nodes.find((node) => node.kind === 'Deployment')
    expect(ingress.x).toBeLessThan(service.x)
    expect(service.x).toBeLessThan(deployment.x)
    expect(layout.groups.map((group) => group.key)).toEqual(['entry', 'network', 'workload'])
  })

  it('creates one navigable column per namespace', () => {
    const layout = buildTopologyLayout(nodes, 'namespace')
    expect(layout.groups.map((group) => group.key)).toEqual(['prod', 'system'])
    expect(new Set(layout.nodes.filter((node) => node.namespace === 'prod').map((node) => node.x)).size).toBe(1)
  })
})
