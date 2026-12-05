import { EmptyState } from '../../components/Skeleton'
import { StatusBadge } from '../../components/StatusBadge'
import { VirtualTable } from '../../components/VirtualTable'
import type { MonitorSnapshot, PvcSummary } from '../../types'

export function StoragePage({ snapshot }: { snapshot: MonitorSnapshot }) {
  return (
    <div className="space-y-4">
      <div>
        <h1 className="text-base font-semibold tracking-tight">Storage (PVCs)</h1>
        <p className="text-xs text-zinc-500 dark:text-zinc-400">
          PersistentVolumeClaim binding state, capacity, and StorageClass assignments.
        </p>
      </div>

      {snapshot.pvcs.length === 0 ? (
        <EmptyState title="No PVCs found" description="No PersistentVolumeClaims found in monitored namespaces." />
      ) : (
        <VirtualTable<PvcSummary>
          items={snapshot.pvcs}
          rowKey={(p) => `${p.namespace}/${p.name}`}
          columns={[
            { key: 'ns', header: 'Namespace', render: (p) => <span className="font-mono">{p.namespace}</span> },
            { key: 'name', header: 'Name', render: (p) => <span className="font-mono font-medium">{p.name}</span> },
            { key: 'sc', header: 'StorageClass', render: (p) => <span className="font-mono">{p.storageClass ?? '-'}</span> },
            { key: 'cap', header: 'Capacity', render: (p) => <span className="font-mono">{p.capacity ?? '-'}</span> },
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
    </div>
  )
}
