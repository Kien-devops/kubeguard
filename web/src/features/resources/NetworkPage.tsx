import { EmptyState } from '../../components/Skeleton'
import { StatusBadge } from '../../components/StatusBadge'
import { VirtualTable } from '../../components/VirtualTable'
import type { IngressSummary, MonitorSnapshot, ServiceSummary } from '../../types'

export function NetworkPage({ snapshot }: { snapshot: MonitorSnapshot }) {
  return (
    <div className="space-y-6">
      <div>
        <h1 className="text-base font-semibold tracking-tight">Network (Services &amp; Ingresses)</h1>
        <p className="text-xs text-zinc-500 dark:text-zinc-400">
          Service endpoint readiness and Ingress backend validation.
        </p>
      </div>

      <section className="space-y-2">
        <h2 className="text-xs font-mono uppercase tracking-wider text-zinc-500">
          Services ({snapshot.services.length})
        </h2>
        {snapshot.services.length === 0 ? (
          <EmptyState title="No services" description="No services found in monitored namespaces." />
        ) : (
          <VirtualTable<ServiceSummary>
            items={snapshot.services}
            rowKey={(s) => `${s.namespace}/${s.name}`}
            maxHeightClass="h-[340px]"
            columns={[
              { key: 'ns', header: 'Namespace', render: (s) => <span className="font-mono">{s.namespace}</span> },
              { key: 'name', header: 'Name', render: (s) => <span className="font-mono font-medium">{s.name}</span> },
              { key: 'type', header: 'Type', render: (s) => <span className="font-mono">{s.serviceType}</span> },
              { key: 'ep', header: 'Ready Endpoints', render: (s) => <span className="font-mono">{s.readyEndpoints}</span> },
              {
                key: 'healthy',
                header: 'Status',
                render: (s) => (
                  <StatusBadge
                    variant={s.healthy ? 'healthy' : 'critical'}
                    label={s.healthy ? 'Healthy' : '0 Endpoints'}
                  />
                ),
              },
            ]}
          />
        )}
      </section>

      <section className="space-y-2">
        <h2 className="text-xs font-mono uppercase tracking-wider text-zinc-500">
          Ingresses ({snapshot.ingresses.length})
        </h2>
        {snapshot.ingresses.length === 0 ? (
          <EmptyState title="No ingresses" description="No ingresses found in monitored namespaces." />
        ) : (
          <VirtualTable<IngressSummary>
            items={snapshot.ingresses}
            rowKey={(i) => `${i.namespace}/${i.name}`}
            maxHeightClass="h-[260px]"
            columns={[
              { key: 'ns', header: 'Namespace', render: (i) => <span className="font-mono">{i.namespace}</span> },
              { key: 'name', header: 'Name', render: (i) => <span className="font-mono font-medium">{i.name}</span> },
              { key: 'hosts', header: 'Hosts', render: (i) => <span className="font-mono">{i.hosts.join(', ') || '-'}</span> },
              {
                key: 'healthy',
                header: 'Status',
                render: (i) => (
                  <StatusBadge
                    variant={i.healthy ? 'healthy' : 'warning'}
                    label={i.healthy ? 'Valid' : 'Broken Backend'}
                  />
                ),
              },
            ]}
          />
        )}
      </section>
    </div>
  )
}
