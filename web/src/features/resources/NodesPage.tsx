import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { ShieldAlert, Unlock, Lock } from 'lucide-react'
import { cordonNode, drainNode, fetchMetricsHistory, fetchPolicies } from '../../api/client'
import { ResourceDrawer, type ResourceDrawerTarget } from '../../components/ResourceDrawer'
import { EmptyState } from '../../components/Skeleton'
import { Sparkline } from '../../components/Sparkline'
import { StatusBadge } from '../../components/StatusBadge'
import { useToast } from '../../components/ToastProvider'
import type { DrainNodeResponse, MonitorSnapshot, NodeSummary } from '../../types'
import {
  calcPercent,
  formatBytesShort,
  parseCpuMillicores,
  parseMemoryBytes,
} from '../../utils/k8sUnits'

export function NodesPage({ snapshot }: { snapshot: MonitorSnapshot }) {
  const { pushToast } = useToast()
  const [drawerTarget, setDrawerTarget] = useState<ResourceDrawerTarget | null>(null)
  const [drainPreview, setDrainPreview] = useState<DrainNodeResponse | null>(null)
  const [busyNode, setBusyNode] = useState<string | null>(null)

  const { data: policies } = useQuery({
    queryKey: ['policies'],
    queryFn: fetchPolicies,
    staleTime: 15_000,
  })
  const mutationsEnabled = Boolean(policies?.mutations?.effectiveEnabled)

  const { data: history } = useQuery({
    queryKey: ['metrics-history'],
    queryFn: fetchMetricsHistory,
    refetchInterval: 15_000,
  })

  const handleCordon = async (node: NodeSummary) => {
    setBusyNode(node.name)
    try {
      await cordonNode(node.name, !node.unschedulable)
      pushToast(
        `${node.unschedulable ? 'Uncordoned' : 'Cordoned'} node ${node.name}`,
        'success',
      )
    } catch (err) {
      pushToast(err instanceof Error ? err.message : 'Node update failed', 'error')
    } finally {
      setBusyNode(null)
    }
  }

  const handleDrain = async (nodeName: string, dryRun: boolean) => {
    setBusyNode(nodeName)
    try {
      const res = await drainNode(nodeName, { dryRun })
      if (dryRun) {
        setDrainPreview(res)
      } else {
        pushToast(
          `Drained ${nodeName}: ${res.evicted.length} evicted, ${res.skipped.length} skipped`,
          res.errors.length > 0 ? 'error' : 'success',
        )
        setDrainPreview(null)
      }
    } catch (err) {
      pushToast(err instanceof Error ? err.message : 'Drain failed', 'error')
    } finally {
      setBusyNode(null)
    }
  }

  const openNodeDrawer = (n: NodeSummary) => {
    const podsOnNode = snapshot.pods.filter((p) => p.nodeName === n.name)
    const unhealthyCount = podsOnNode.filter((p) => Boolean(p.issue)).length

    setDrawerTarget({
      kind: 'Node',
      name: n.name,
      healthy: n.ready && n.conditions.length === 0,
      statusLabel: n.unschedulable ? 'Cordoned' : n.ready ? 'Ready' : 'NotReady',
      topologyId: `Node:${n.name}`,
      topologyPreset: 'compute',
      details: [
        { label: 'Readiness', value: n.ready ? 'Ready' : 'NotReady', alert: !n.ready },
        { label: 'Schedulable', value: n.unschedulable ? 'Cordoned (NoSchedule)' : 'Active', alert: n.unschedulable },
        { label: 'Scheduled Pods', value: `${podsOnNode.length} (${unhealthyCount} unhealthy)` },
        { label: 'CPU Capacity', value: n.cpuCapacity },
        { label: 'CPU Allocatable', value: n.cpuAllocatable },
        { label: 'CPU Usage', value: n.cpuUsage ?? 'n/a' },
        { label: 'Mem Capacity', value: n.memoryCapacity },
        { label: 'Mem Allocatable', value: n.memoryAllocatable },
        { label: 'Mem Usage', value: n.memoryUsage ?? 'n/a' },
        ...(n.taints.length > 0
          ? [{
              label: 'Taints',
              value: n.taints.map((t) => `${t.key}${t.value ? `=${t.value}` : ''}:${t.effect}`).join(', '),
            }]
          : []),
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
          Node readiness, pressure conditions, live CPU/RAM sparklines, and cordon/drain lifecycle actions.
        </p>
      </div>

      {drainPreview && (
        <div className="rounded-lg border border-amber-500/40 bg-amber-500/5 p-4 space-y-2 text-xs font-mono">
          <div className="font-semibold text-amber-700 dark:text-amber-300">
            Drain Dry-Run Preview: {drainPreview.node}
          </div>
          <div>Would evict ({drainPreview.evicted.length}): {drainPreview.evicted.join(', ') || 'none'}</div>
          <div className="text-zinc-500">Skipped ({drainPreview.skipped.length}): {drainPreview.skipped.join(', ') || 'none'}</div>
          <div className="flex items-center gap-2 pt-1">
            <button
              type="button"
              disabled={busyNode === drainPreview.node}
              onClick={() => handleDrain(drainPreview.node, false)}
              className="px-3 py-1 rounded-md bg-amber-600 text-white text-xs font-mono"
            >
              Confirm Drain
            </button>
            <button
              type="button"
              onClick={() => setDrainPreview(null)}
              className="px-3 py-1 rounded-md border border-zinc-300 dark:border-zinc-700 text-xs font-mono"
            >
              Cancel
            </button>
          </div>
        </div>
      )}

      {snapshot.nodes.length === 0 ? (
        <EmptyState title="No nodes found" description="Waiting for node inventory from Kubernetes API." />
      ) : (
        <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
          {snapshot.nodes.map((n) => {
            const cpuPct = calcPercent(parseCpuMillicores(n.cpuUsage), parseCpuMillicores(n.cpuAllocatable))
            const memUsed = parseMemoryBytes(n.memoryUsage)
            const memTotal = parseMemoryBytes(n.memoryAllocatable)
            const memPct = calcPercent(memUsed, memTotal)
            const oomRisk = (memPct ?? 0) >= 85
            const podsOnNode = snapshot.pods.filter((p) => p.nodeName === n.name).length
            const nodeSamples = history?.nodes[n.name] ?? []
            const cpuSeries = nodeSamples.map((s) => s.cpuMillicores)
            const memSeries = nodeSamples.map((s) => s.memoryBytes)

            return (
              <div
                key={n.name}
                className="rounded-lg border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/60 hover:border-sky-500/40 p-4 space-y-3 transition-colors"
              >
                <button
                  type="button"
                  onClick={() => openNodeDrawer(n)}
                  className="w-full text-left space-y-3"
                >
                  <div className="flex items-center justify-between gap-2">
                    <div className="flex items-center gap-2 min-w-0">
                      <span className="text-sm font-mono font-semibold truncate">{n.name}</span>
                      <span className="text-[11px] font-mono text-zinc-500 tabular-nums">
                        {podsOnNode} pods
                      </span>
                      {n.unschedulable && (
                        <StatusBadge variant="warning" label="Cordoned" />
                      )}
                      {oomRisk && (
                        <StatusBadge variant="critical" label="MEM HIGH" />
                      )}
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
                      <Sparkline values={cpuSeries} stroke="#0ea5e9" height={20} />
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
                          className={`h-full rounded-full ${oomRisk ? 'bg-red-500' : 'bg-emerald-500'}`}
                          style={{ width: `${memPct ?? 0}%` }}
                        />
                      </div>
                      <Sparkline values={memSeries} stroke={oomRisk ? '#ef4444' : '#10b981'} height={20} />
                      <div className="text-[10px] text-zinc-400">
                        {memUsed !== null
                          ? `${formatBytesShort(memUsed)} / ${formatBytesShort(memTotal)}`
                          : `Alloc: ${formatBytesShort(memTotal)}`}
                      </div>
                    </div>
                  </div>

                  {n.taints.length > 0 && (
                    <div className="flex flex-wrap gap-1">
                      {n.taints.map((t) => (
                        <span
                          key={`${t.key}-${t.effect}`}
                          className="px-1.5 py-0.5 rounded bg-zinc-100 dark:bg-zinc-800 text-[10px] font-mono text-zinc-600 dark:text-zinc-300"
                        >
                          {t.key}:{t.effect}
                        </span>
                      ))}
                    </div>
                  )}

                  {n.conditions.length > 0 && (
                    <div className="text-xs font-mono text-amber-600 dark:text-amber-400">
                      Conditions: {n.conditions.join(', ')}
                    </div>
                  )}
                </button>

                {mutationsEnabled && (
                  <div className="pt-2 border-t border-zinc-200 dark:border-zinc-800 flex items-center gap-2">
                    <button
                      type="button"
                      disabled={busyNode === n.name}
                      onClick={() => handleCordon(n)}
                      className="inline-flex items-center gap-1 px-2.5 py-1 rounded-md border border-zinc-300 dark:border-zinc-700 hover:bg-zinc-100 dark:hover:bg-zinc-800 text-[11px] font-mono"
                    >
                      {n.unschedulable ? <Unlock className="w-3 h-3" /> : <Lock className="w-3 h-3" />}
                      {n.unschedulable ? 'Uncordon' : 'Cordon'}
                    </button>
                    <button
                      type="button"
                      disabled={busyNode === n.name}
                      onClick={() => handleDrain(n.name, true)}
                      className="inline-flex items-center gap-1 px-2.5 py-1 rounded-md border border-amber-500/40 text-amber-700 dark:text-amber-300 hover:bg-amber-500/10 text-[11px] font-mono"
                    >
                      <ShieldAlert className="w-3 h-3" /> Drain (Preview)
                    </button>
                  </div>
                )}
              </div>
            )
          })}
        </div>
      )}

      <ResourceDrawer target={drawerTarget} onClose={() => setDrawerTarget(null)} />
    </div>
  )
}
