import { useState } from 'react'
import { ResourceDrawer, type ResourceDrawerTarget } from '../../components/ResourceDrawer'
import { EmptyState } from '../../components/Skeleton'
import { StatusBadge } from '../../components/StatusBadge'
import type { MonitorSnapshot, NodeSummary } from '../../types'
import {
  calcPercent,
  formatBytesShort,
  parseCpuMillicores,
  parseMemoryBytes,
} from '../../utils/k8sUnits'

export function NodesPage({ snapshot }: { snapshot: MonitorSnapshot }) {
  const [drawerTarget, setDrawerTarget] = useState<ResourceDrawerTarget | null>(null)

  const openNodeDrawer = (n: NodeSummary) => {
    const podsOnNode = snapshot.pods.filter((p) => p.nodeName === n.name)
    const unhealthyCount = podsOnNode.filter((p) => Boolean(p.issue)).length

    setDrawerTarget({
      kind: 'Node',
      name: n.name,
      healthy: n.ready && n.conditions.length === 0,
      statusLabel: n.ready ? 'Ready' : 'NotReady',
      topologyId: `Node:${n.name}`,
      topologyPreset: 'compute',
      details: [
        { label: 'Readiness', value: n.ready ? 'Ready' : 'NotReady', alert: !n.ready },
        { label: 'Scheduled Pods', value: `${podsOnNode.length} (${unhealthyCount} unhealthy)` },
        { label: 'CPU Capacity', value: n.cpuCapacity },
        { label: 'CPU Allocatable', value: n.cpuAllocatable },
        { label: 'CPU Usage', value: n.cpuUsage ?? 'n/a' },
        { label: 'Mem Capacity', value: n.memoryCapacity },
        { label: 'Mem Allocatable', value: n.memoryAllocatable },
        { label: 'Mem Usage', value: n.memoryUsage ?? 'n/a' },
        ...(n.conditions.length > 0
          ? [{ label: 'Pressure Conditions', value: n.conditions.join(', '), alert: true }]
          : []),
      ],
    })
  }

  return (
    <div className="space-y-4">
      <div>
        <h1 className="text-base font-semibold tracking-tight">Nodes ({snapshot.nodes.length})</h1>
        <p className="text-xs text-zinc-500 dark:text-zinc-400">
          Node readiness, pressure conditions, capacity, and utilization. Click a node to inspect or open in Compute Topology.
        </p>
      </div>

      {snapshot.nodes.length === 0 ? (
        <EmptyState title="No nodes found" description="Waiting for node inventory from Kubernetes API." />
      ) : (
        <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
          {snapshot.nodes.map((n) => {
            const cpuPct = calcPercent(parseCpuMillicores(n.cpuUsage), parseCpuMillicores(n.cpuAllocatable))
            const memUsed = parseMemoryBytes(n.memoryUsage)
            const memTotal = parseMemoryBytes(n.memoryAllocatable)
            const memPct = calcPercent(memUsed, memTotal)
            const podsOnNode = snapshot.pods.filter((p) => p.nodeName === n.name).length

            return (
              <button
                key={n.name}
                type="button"
                onClick={() => openNodeDrawer(n)}
                className="text-left rounded-lg border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/60 hover:border-sky-500/40 p-4 space-y-3 transition-colors"
              >
                <div className="flex items-center justify-between gap-2">
                  <div className="flex items-center gap-2 min-w-0">
                    <span className="text-sm font-mono font-semibold truncate">{n.name}</span>
                    <span className="text-[11px] font-mono text-zinc-500 tabular-nums">
                      {podsOnNode} pods
                    </span>
                  </div>
                  <StatusBadge
                    variant={n.ready && n.conditions.length === 0 ? 'healthy' : 'critical'}
                    label={n.ready ? 'Ready' : 'NotReady'}
                  />
                </div>

                <div className="grid grid-cols-2 gap-3 text-xs font-mono tabular-nums">
                  <div className="space-y-1">
                    <div className="flex justify-between text-[11px] text-zinc-500">
                      <span>CPU</span>
                      <span>{cpuPct !== null ? `${cpuPct}%` : n.cpuAllocatable}</span>
                    </div>
                    <div className="h-1.5 rounded-full bg-zinc-200 dark:bg-zinc-800 overflow-hidden">
                      <div
                        className="h-full rounded-full bg-sky-500"
                        style={{ width: `${cpuPct ?? 0}%` }}
                      />
                    </div>
                    <div className="text-[10px] text-zinc-400">
                      {n.cpuUsage ? `${n.cpuUsage} / ${n.cpuAllocatable}` : `Alloc: ${n.cpuAllocatable}`}
                    </div>
                  </div>

                  <div className="space-y-1">
                    <div className="flex justify-between text-[11px] text-zinc-500">
                      <span>MEM</span>
                      <span>{memPct !== null ? `${memPct}%` : formatBytesShort(memTotal)}</span>
                    </div>
                    <div className="h-1.5 rounded-full bg-zinc-200 dark:bg-zinc-800 overflow-hidden">
                      <div
                        className="h-full rounded-full bg-sky-500"
                        style={{ width: `${memPct ?? 0}%` }}
                      />
                    </div>
                    <div className="text-[10px] text-zinc-400">
                      {memUsed !== null
                        ? `${formatBytesShort(memUsed)} / ${formatBytesShort(memTotal)}`
                        : `Alloc: ${formatBytesShort(memTotal)}`}
                    </div>
                  </div>
                </div>

                {n.conditions.length > 0 && (
                  <div className="text-xs font-mono text-amber-600 dark:text-amber-400">
                    Conditions: {n.conditions.join(', ')}
                  </div>
                )}
              </button>
            )
          })}
        </div>
      )}

      <ResourceDrawer target={drawerTarget} onClose={() => setDrawerTarget(null)} />
    </div>
  )
}
