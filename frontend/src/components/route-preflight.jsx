import { useMutation } from '@tanstack/react-query'
import { api } from '../lib/api'
import { Button, ErrorState } from './ui'

export function RoutePreflight({ environmentId, domain, tlsMode }) {
  const check = useMutation({
    mutationFn: () => api('/routes/preflight', { method: 'POST', body: { environment_id: environmentId, domain } }),
  })
  const result = check.data
  return <section className="space-y-3 rounded-[var(--radius-sm)] border p-3" aria-labelledby="route-preflight-title">
    <div className="flex flex-wrap items-start justify-between gap-3">
      <div>
        <h3 id="route-preflight-title" className="text-sm font-semibold">Domain and HTTPS setup</h3>
        <p className="mt-1 text-xs text-muted">Point DNS at your Nginx ingress address.</p>
      </div>
      <Button size="sm" variant="secondary" disabled={!environmentId || !domain.trim()}
        loading={check.isPending} onClick={() => check.mutate()}>Check route readiness</Button>
    </div>
    {tlsMode === 'acme' && <p className="text-xs text-muted">Allow the ACME challenge through your proxy so Nginx UI can issue the certificate.</p>}
    {tlsMode === 'existing' && <p className="text-xs text-muted">Choose an unexpired certificate in Nginx UI that covers this domain.</p>}
    {check.error && <ErrorState error={check.error} />}
    {result && <ul className="space-y-1 text-xs text-muted" role="status">
      <li>{result.dns_status === 'resolved' ? <>DNS resolves to <code>{result.addresses.join(', ')}</code>. Confirm these addresses lead to your ingress.</> :
        result.dns_status === 'timeout' ? 'DNS lookup timed out. Check the resolver or retry after DNS propagates.' :
          'No address resolved. Add an A or AAAA record or check DNS propagation.'}</li>
      <li>{result.proxy_connected ? 'Nginx UI is connected.' : 'Connect Nginx UI before reconciling this route.'}</li>
      <li>{result.active_release ? 'The environment has an active release.' : 'Deploy and promote a release before the route can receive traffic.'}</li>
    </ul>}
  </section>
}
