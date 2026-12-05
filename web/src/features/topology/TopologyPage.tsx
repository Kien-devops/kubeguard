import { useMemo, useState } from 'react'
import { EmptyState } from '../../components/Skeleton'
import { StatusBadge } from '../../components/StatusBadge'
import type { MonitorSnapshot } from '../../types'

export function TopologyPage({ snapshot }: { snapshot: MonitorSnapshot }) {
  const [kindFilter, setKindFilter] = useState('all')
  const [onlyUnhealthy, setOnlyUnhealthy] = useState(false)

  const { nodes, edges } = snapshot.topology

  const kinds = useMemo(() => {
    const set = new Set(nodes.map((n) => n.kind))
    return ['all', ...Array.from(set).sort()]
  }, [nodes])

  const visibleNodes = useMemo(() => {
    return nodes.filter((n) => {
      if (kindFilter !== 'all' && n.kind !== kindFilter) return false
      if (onlyUnhealthy && n.healthy) return false
      return true
    })
  }, [nodes, kindFilter, onlyUnhealthy])

  const visibleIds = new Set(visibleNodes.map((n) => n.id))
  const visibleEdges = edges.filter((e) => visibleIds.has(e.from) || visibleIds.has(e.to))

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-base font-semibold tracking-tight">Dependency Topology</h1>
          <p className="text-xs text-zinc-500 dark:text-zinc-400">
            Workload → ReplicaSet → Pod → Node / PVC / ConfigMap / Secret (metadata only) and Service / Ingress routes.
          </p>
        </div>

        <div className="flex items-center gap-2">
          <select
            value={kindFilter}
            onChange={(e) => setKindFilter(e.target.value)}
            className="px-2.5 py-1.5 rounded border border-zinc-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-xs font-mono"
          >
            {kinds.map((k) => (
              <option key={k} value={k}>
                {k === 'all' ? 'Kind: All' : k}
              </option>
            ))}
          </select>
          <label className="inline-flex items-center gap-1.5 text-xs font-mono px-2.5 py-1.5 rounded border border-zinc-300 dark:border-zinc-700">
            <input
              type="checkbox"
              checked={onlyUnhealthy}
              onChange={(e) => setOnlyUnhealthy(e.target.checked)}
            />
            Unhealthy only
          </label>
        </div>
      </div>

      {nodes.length === 0 ? (
        <EmptyState title="No topology graph yet" description="Waiting for cluster snapshot." />
      ) : (
        <div className="grid grid-cols-1 lg:grid-cols-2 gap-4">
          <div className="rounded border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/60 p-4 space-y-2 max-h-[540px] overflow-y-auto">
            <h2 className="text-xs font-mono uppercase tracking-wider text-zinc-500">
              Nodes ({visibleNodes.length})
            </h2>
            <div className="space-y-1.5">
              {visibleNodes.map((n) => (
                <div
                  key={n.id}
                  className="px-3 py-2 rounded border border-zinc-200 dark:border-zinc-800 flex items-center justify-between gap-2 text-xs font-mono"
                >
                  <div className="truncate">
                    <span className="text-zinc-500">{n.kind}:</span>{' '}
                    <span className="font-medium">
                      {n.namespace ? `${n.namespace}/${n.name}` : n.name}
                    </span>
                  </div>
                  <StatusBadge
                    variant={n.healthy ? 'healthy' : 'critical'}
                    label={n.statusLabel ?? (n.healthy ? 'OK' : 'FAIL')}
                  />
                </div>
              ))}
            </div>
          </div>

          <div className="rounded border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/60 p-4 space-y-2 max-h-[540px] overflow-y-auto">
            <h2 className="text-xs font-mono uppercase tracking-wider text-zinc-500">
              Dependency Edges ({visibleEdges.length})
            </h2>
            <div className="space-y-1.5 text-xs font-mono">
              {visibleEdges.map((e, i) => (
                <div
                  key={i}
                  className="px-3 py-2 rounded border border-zinc-200 dark:border-zinc-800 flex items-center justify-between gap-2"
                >
                  <span className="truncate">{e.from}</span>
                  <span className="text-sky-600 dark:text-sky-400 shrink-0">--{e.relation}--&gt;</span>
                  <span className="truncate">{e.to}</span>
                </div>
              ))}
            </div>
          </div>
        </div>
      )}
    </div>
  )
}
