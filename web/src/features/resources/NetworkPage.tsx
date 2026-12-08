import { useMemo, useState } from 'react'
import { ResourceDrawer, type ResourceDrawerTarget } from '../../components/ResourceDrawer'
import { EmptyState } from '../../components/Skeleton'
import { StatusBadge } from '../../components/StatusBadge'
import { VirtualTable } from '../../components/VirtualTable'
import { useNamespace } from '../../hooks/useNamespace'
import type { IngressSummary, MonitorSnapshot, ServiceSummary } from '../../types'

export function NetworkPage({ snapshot }: { snapshot: MonitorSnapshot }) {
  const { namespace } = useNamespace()
  const [drawerTarget, setDrawerTarget] = useState<ResourceDrawerTarget | null>(null)

  const services = useMemo(
    () =>
      namespace === 'all'
        ? snapshot.services
        : snapshot.services.filter((s) => s.namespace === namespace),
    [snapshot.services, namespace],
  )

  const ingresses = useMemo(
    () =>
      namespace === 'all'
        ? snapshot.ingresses
        : snapshot.ingresses.filter((i) => i.namespace === namespace),
    [snapshot.ingresses, namespace],
  )

  const openServiceDrawer = (s: ServiceSummary) => {
    setDrawerTarget({
      kind: 'Service',
      name: s.name,
      namespace: s.namespace,
      healthy: s.healthy,
      statusLabel: s.healthy ? 'Healthy' : '0 Endpoints',
      topologyId: `Service:${s.namespace}/${s.name}`,
      topologyPreset: 'traffic',
      details: [
        { label: 'Type', value: s.serviceType },
        { label: 'ClusterIP', value: s.clusterIp },
        { label: 'Ready Endpoints', value: String(s.readyEndpoints), alert: !s.healthy },
        { label: 'Target Pods', value: s.targetPods.join(', ') || 'none' },
      ],
    })
  }

  const openIngressDrawer = (i: IngressSummary) => {
    setDrawerTarget({
      kind: 'Ingress',
      name: i.name,
      namespace: i.namespace,
      healthy: i.healthy,
      statusLabel: i.healthy ? 'Valid' : 'Broken Backend',
      topologyId: `Ingress:${i.namespace}/${i.name}`,
      topologyPreset: 'traffic',
      details: [
        { label: 'Hosts', value: i.hosts.join(', ') || '-' },
        { label: 'Backend Services', value: i.backendServices.join(', ') || '-' },
        ...(i.probeStatus !== undefined
          ? [
              {
                label: 'HTTP Probe',
                value: `HTTP ${i.probeStatus} (${i.probeLatencyMs ?? 0}ms)`,
                alert: i.probeOk === false,
              },
            ]
          : []),
        ...(i.issue ? [{ label: 'Issue', value: i.issue, alert: true }] : []),
      ],
    })
  }

  return (
    <div className="space-y-6">
      <div>
        <h1 className="text-base font-semibold tracking-tight">Network (Services &amp; Ingresses)</h1>
        <p className="text-xs text-zinc-500 dark:text-zinc-400">
          Service endpoint readiness and Ingress backend validation. Click any row to inspect or trace in Topology.
        </p>
      </div>

      <section className="space-y-2">
        <h2 className="text-xs font-mono uppercase tracking-wider text-zinc-500">
          Services ({services.length})
        </h2>
        {services.length === 0 ? (
          <EmptyState title="No services" description="No services found in monitored namespaces." />
        ) : (
          <VirtualTable<ServiceSummary>
            items={services}
            rowKey={(s) => `${s.namespace}/${s.name}`}
            maxHeightClass="h-[340px]"
            onRowClick={openServiceDrawer}
            columns={[
              { key: 'ns', header: 'Namespace', render: (s) => <span className="font-mono">{s.namespace}</span> },
              { key: 'name', header: 'Name', render: (s) => <span className="font-mono font-medium">{s.name}</span> },
              { key: 'type', header: 'Type', render: (s) => <span className="font-mono">{s.serviceType}</span> },
              { key: 'ep', header: 'Ready Endpoints', render: (s) => <span className="font-mono tabular-nums">{s.readyEndpoints}</span> },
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
          Ingresses ({ingresses.length})
        </h2>
        {ingresses.length === 0 ? (
          <EmptyState title="No ingresses" description="No ingresses found in monitored namespaces." />
        ) : (
          <VirtualTable<IngressSummary>
            items={ingresses}
            rowKey={(i) => `${i.namespace}/${i.name}`}
            maxHeightClass="h-[260px]"
            onRowClick={openIngressDrawer}
            columns={[
              { key: 'ns', header: 'Namespace', render: (i) => <span className="font-mono">{i.namespace}</span> },
              { key: 'name', header: 'Name', render: (i) => <span className="font-mono font-medium">{i.name}</span> },
              { key: 'hosts', header: 'Hosts', render: (i) => <span className="font-mono">{i.hosts.join(', ') || '-'}</span> },
              {
                key: 'probe',
                header: 'HTTP Probe',
                render: (i) =>
                  i.probeStatus !== undefined ? (
                    <span
                      className={`font-mono tabular-nums ${
                        i.probeOk === false
                          ? 'text-red-600 dark:text-red-400 font-medium'
                          : 'text-emerald-600 dark:text-emerald-400'
                      }`}
                    >
                      {i.probeStatus} · {i.probeLatencyMs ?? 0}ms
                    </span>
                  ) : (
                    <span className="font-mono text-zinc-400">-</span>
                  ),
              },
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

      <ResourceDrawer target={drawerTarget} onClose={() => setDrawerTarget(null)} />
    </div>
  )
}
