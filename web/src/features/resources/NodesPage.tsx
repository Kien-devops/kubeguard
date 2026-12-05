import { EmptyState } from '../../components/Skeleton'
import { StatusBadge } from '../../components/StatusBadge'
import type { MonitorSnapshot } from '../../types'

export function NodesPage({ snapshot }: { snapshot: MonitorSnapshot }) {
  return (
    <div className="space-y-4">
      <div>
        <h1 className="text-base font-semibold tracking-tight">Nodes ({snapshot.nodes.length})</h1>
        <p className="text-xs text-zinc-500 dark:text-zinc-400">
          Node readiness, pressure conditions, capacity, and optional metrics-server usage.
        </p>
      </div>

      {snapshot.nodes.length === 0 ? (
        <EmptyState title="No nodes found" description="Waiting for node inventory from Kubernetes API." />
      ) : (
        <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
          {snapshot.nodes.map((n) => (
            <div
              key={n.name}
              className="rounded border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/60 p-4 space-y-2"
            >
              <div className="flex items-center justify-between">
                <span className="text-sm font-mono font-medium">{n.name}</span>
                <StatusBadge
                  variant={n.ready && n.conditions.length === 0 ? 'healthy' : 'critical'}
                  label={n.ready ? 'Ready' : 'NotReady'}
                />
              </div>
              <div className="grid grid-cols-2 gap-2 text-xs font-mono text-zinc-600 dark:text-zinc-400">
                <div>CPU Allocatable: {n.cpuAllocatable}</div>
                <div>Mem Allocatable: {n.memoryAllocatable}</div>
                <div>CPU Usage: {n.cpuUsage ?? 'n/a'}</div>
                <div>Mem Usage: {n.memoryUsage ?? 'n/a'}</div>
              </div>
              {n.conditions.length > 0 && (
                <div className="text-xs font-mono text-amber-600 dark:text-amber-400">
                  Conditions: {n.conditions.join(', ')}
                </div>
              )}
            </div>
          ))}
        </div>
      )}
    </div>
  )
}
