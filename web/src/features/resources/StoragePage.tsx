import { useMemo, useState } from 'react'
import { ResourceDrawer, type ResourceDrawerTarget } from '../../components/ResourceDrawer'
import { EmptyState } from '../../components/Skeleton'
import { StatusBadge } from '../../components/StatusBadge'
import { VirtualTable } from '../../components/VirtualTable'
import { useNamespace } from '../../hooks/useNamespace'
import type { MonitorSnapshot, PvcSummary } from '../../types'

export function StoragePage({ snapshot }: { snapshot: MonitorSnapshot }) {
  const { namespace } = useNamespace()
  const [drawerTarget, setDrawerTarget] = useState<ResourceDrawerTarget | null>(null)

  const pvcs = useMemo(
    () =>
      namespace === 'all'
        ? snapshot.pvcs
        : snapshot.pvcs.filter((p) => p.namespace === namespace),
    [snapshot.pvcs, namespace],
  )

  const openPvcDrawer = (p: PvcSummary) => {
    const mountedBy = snapshot.pods
      .filter((pod) => pod.namespace === p.namespace && pod.pvcRefs.includes(p.name))
      .map((pod) => pod.name)

    setDrawerTarget({
      kind: 'PersistentVolumeClaim',
      name: p.name,
      namespace: p.namespace,
      healthy: p.healthy,
      statusLabel: p.phase,
      topologyId: `PersistentVolumeClaim:${p.namespace}/${p.name}`,
      topologyPreset: 'compute',
      details: [
        { label: 'Phase', value: p.phase, alert: !p.healthy },
        { label: 'StorageClass', value: p.storageClass ?? '-' },
        { label: 'Capacity', value: p.capacity ?? '-' },
        { label: 'Mounted By Pods', value: mountedBy.join(', ') || 'unmounted' },
      ],
    })
  }

  return (
    <div className="space-y-4">
      <div>
        <h1 className="text-base font-semibold tracking-tight">Storage (PVCs)</h1>
        <p className="text-xs text-zinc-500 dark:text-zinc-400">
          PersistentVolumeClaim binding state, capacity, and StorageClass assignments. Click a PVC to inspect mounts.
        </p>
      </div>

      {pvcs.length === 0 ? (
        <EmptyState title="No PVCs found" description="No PersistentVolumeClaims found in monitored namespaces." />
      ) : (
        <VirtualTable<PvcSummary>
          items={pvcs}
          rowKey={(p) => `${p.namespace}/${p.name}`}
          onRowClick={openPvcDrawer}
          columns={[
            { key: 'ns', header: 'Namespace', render: (p) => <span className="font-mono">{p.namespace}</span> },
            { key: 'name', header: 'Name', render: (p) => <span className="font-mono font-medium">{p.name}</span> },
            { key: 'sc', header: 'StorageClass', render: (p) => <span className="font-mono">{p.storageClass ?? '-'}</span> },
            { key: 'cap', header: 'Capacity', render: (p) => <span className="font-mono tabular-nums">{p.capacity ?? '-'}</span> },
            {
              key: 'phase',
              header: 'Phase',
              render: (p) => (
                <StatusBadge
                  variant={p.healthy ? 'healthy' : p.phase === 'Lost' ? 'critical' : 'warning'}
                  label={p.phase}
                />
              ),
            },
          ]}
        />
      )}

      <ResourceDrawer target={drawerTarget} onClose={() => setDrawerTarget(null)} />
    </div>
  )
}
