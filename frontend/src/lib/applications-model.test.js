import { describe, expect, it } from 'vitest'
import { buildApplicationInventory, filterApplications, summarizeApplications } from './applications-model'

const project = { id: 'p1', name: 'Storefront', status: 'active', environment_count: 2, repository: { owner: 'team', name: 'storefront' }, source_strategy: { kind: 'compose' } }
const deployment = { id: 'd1', project_id: 'p1', project_name: 'Storefront', engine: 'docker', runtime_name: 'storefront-production', status: 'active', active: true, environment_name: 'Production', service_count: 3, updated_at: '2026-11-24T12:00:00Z' }
const route = { id: 'r1', project_name: 'Storefront', domain: 'store.example.test', status: 'active' }

describe('application inventory', () => {
  it('normalizes project deployments and managed Kubernetes applications', () => {
    const items = buildApplicationInventory({
      projects: [project], deployments: [deployment], routes: [route], clusters: [{ id: 'c1', name: 'Edge' }],
      clusterApplications: [{ cluster: { id: 'c1', name: 'Edge' }, application: { id: 'a1', application: 'payments', namespace: 'payments-prod', status: 'ready', components: [{}, {}], updated_at: '2026-11-24T13:00:00Z' } }],
    })
    expect(items).toHaveLength(2)
    expect(items.find((item) => item.name === 'Storefront')).toMatchObject({ runtime: 'docker', serviceCount: 3, routeCount: 1 })
    expect(items.find((item) => item.name === 'payments')).toMatchObject({ runtime: 'kubernetes', runtimeName: 'Edge', serviceCount: 2 })
  })

  it('summarizes and filters without hiding runtime distinctions', () => {
    const items = buildApplicationInventory({ projects: [project], deployments: [deployment], routes: [route] })
    expect(summarizeApplications(items)).toEqual({ total: 1, docker: 1, kubernetes: 0, healthy: 1, attention: 0, routes: 1, services: 3 })
    expect(filterApplications(items, 'team/store', 'docker')).toHaveLength(1)
    expect(filterApplications(items, '', 'kubernetes')).toHaveLength(0)
  })

  it('promotes discovered cluster workloads and deep-links their exact resource', () => {
    const items = buildApplicationInventory({
      discoveredWorkloads: [{
        cluster: { id: 'c1', name: 'Edge' },
        workload: { kind: 'Deployment', name: 'catalog', namespace: 'store-prod', ready: 1, desired: 2, status: 'warning' },
        observedAt: '2026-11-24T14:00:00Z',
      }],
    })
    expect(items).toHaveLength(1)
    expect(items[0]).toMatchObject({ name: 'catalog', kind: 'discovered-kubernetes', status: 'warning', runtime: 'kubernetes' })
    expect(items[0].href).toContain('cluster=c1')
    expect(items[0].href).toContain('focus=store-prod%2FDeployment%2Fcatalog')
    expect(summarizeApplications(items).attention).toBe(1)
  })

  it('does not duplicate a discovered workload already owned by a DEEPLOi manifest', () => {
    const cluster = { id: 'c1', name: 'Edge' }
    const items = buildApplicationInventory({
      clusterApplications: [{ cluster, application: { id: 'a1', application: 'catalog', namespace: 'store-prod', status: 'ready', components: [{ name: 'catalog' }] } }],
      discoveredWorkloads: [{ cluster, workload: { kind: 'Deployment', name: 'catalog', namespace: 'store-prod', ready: 1, desired: 1, status: 'healthy' } }],
    })
    expect(items.map((item) => item.name)).toEqual(['catalog'])
  })
})
