import { useMemo, useState } from 'react'
import { Link } from 'react-router-dom'
import { ZoomIn, ZoomOut, RotateCcw } from 'lucide-react'
import { EmptyState } from '../../components/Skeleton'
import { StatusBadge } from '../../components/StatusBadge'
import type { MonitorSnapshot, TopologyNode } from '../../types'

const COLUMN_X: Record<string, number> = {
  Ingress: 60,
  Service: 270,
  Deployment: 480,
  StatefulSet: 480,
  DaemonSet: 480,
  Job: 480,
  ReplicaSet: 690,
  Pod: 900,
  Node: 1120,
  PersistentVolumeClaim: 1120,
  ConfigMap: 1120,
  Secret: 1120,
}

function columnForKind(kind: string): number {
  return COLUMN_X[kind] ?? 690
}

export function TopologyPage({ snapshot }: { snapshot: MonitorSnapshot }) {
  const [kindFilter, setKindFilter] = useState('all')
  const [onlyUnhealthy, setOnlyUnhealthy] = useState(false)
  const [viewMode, setViewMode] = useState<'graph' | 'list'>('graph')
  const [selectedId, setSelectedId] = useState<string | null>(null)
  const [zoom, setZoom] = useState(1)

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

  const visibleIds = useMemo(() => new Set(visibleNodes.map((n) => n.id)), [visibleNodes])
  const visibleEdges = useMemo(
    () => edges.filter((e) => visibleIds.has(e.from) && visibleIds.has(e.to)),
    [edges, visibleIds],
  )

  const blastSet = useMemo(() => {
    if (!selectedId) return new Set<string>()
    const set = new Set<string>([selectedId])
    for (const e of edges) {
      if (e.from === selectedId) set.add(e.to)
      if (e.to === selectedId) set.add(e.from)
    }
    return set
  }, [selectedId, edges])

  const layout = useMemo(() => {
    const byCol = new Map<number, TopologyNode[]>()
    for (const n of visibleNodes) {
      const x = columnForKind(n.kind)
      const arr = byCol.get(x) ?? []
      arr.push(n)
      byCol.set(x, arr)
    }
    const positions = new Map<string, { x: number; y: number }>()
    let maxRows = 1
    for (const [x, list] of byCol.entries()) {
      maxRows = Math.max(maxRows, list.length)
      list.forEach((node, idx) => {
        positions.set(node.id, { x, y: 40 + idx * 62 })
      })
    }
    const width = 1320
    const height = Math.max(380, 60 + maxRows * 62)
    return { positions, width, height }
  }, [visibleNodes])

  const selectedNode = visibleNodes.find((n) => n.id === selectedId) ?? null
  const relatedIncident = selectedNode
    ? snapshot.incidents.find((inc) =>
        inc.relatedResources.some(
          (r) =>
            r.kind === selectedNode.kind &&
            r.name === selectedNode.name &&
            (r.namespace ?? '') === (selectedNode.namespace ?? ''),
        ),
      )
    : undefined

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-base font-semibold tracking-tight">Dependency Topology</h1>
          <p className="text-xs text-zinc-500 dark:text-zinc-400">
            Ingress → Service → Workload → ReplicaSet → Pod → Node / PVC / ConfigMap / Secret (metadata only). Click a node to inspect blast radius.
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <div className="inline-flex rounded border border-zinc-300 dark:border-zinc-700 overflow-hidden text-xs font-mono">
            <button
              type="button"
              onClick={() => setViewMode('graph')}
              className={`px-2.5 py-1.5 ${viewMode === 'graph' ? 'bg-zinc-900 text-white dark:bg-zinc-100 dark:text-zinc-900' : ''}`}
            >
              Graph
            </button>
            <button
              type="button"
              onClick={() => setViewMode('list')}
              className={`px-2.5 py-1.5 ${viewMode === 'list' ? 'bg-zinc-900 text-white dark:bg-zinc-100 dark:text-zinc-900' : ''}`}
            >
              List
            </button>
          </div>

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
      ) : viewMode === 'graph' ? (
        <div className="space-y-3">
          <div className="rounded border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-950 overflow-hidden">
            <div className="px-3 py-2 border-b border-zinc-200 dark:border-zinc-800 flex items-center justify-between text-xs font-mono text-zinc-500">
              <span>
                {visibleNodes.length} nodes · {visibleEdges.length} edges
                {selectedId ? ` · Blast radius: ${blastSet.size} nodes` : ''}
              </span>
              <div className="flex items-center gap-1">
                <button
                  type="button"
                  onClick={() => setZoom((z) => Math.max(0.5, Number((z - 0.15).toFixed(2))))}
                  className="p-1 rounded hover:bg-zinc-100 dark:hover:bg-zinc-800"
                  title="Zoom out"
                >
                  <ZoomOut className="w-3.5 h-3.5" />
                </button>
                <span className="px-1">{Math.round(zoom * 100)}%</span>
                <button
                  type="button"
                  onClick={() => setZoom((z) => Math.min(1.6, Number((z + 0.15).toFixed(2))))}
                  className="p-1 rounded hover:bg-zinc-100 dark:hover:bg-zinc-800"
                  title="Zoom in"
                >
                  <ZoomIn className="w-3.5 h-3.5" />
                </button>
                <button
                  type="button"
                  onClick={() => {
                    setZoom(1)
                    setSelectedId(null)
                  }}
                  className="p-1 rounded hover:bg-zinc-100 dark:hover:bg-zinc-800"
                  title="Reset"
                >
                  <RotateCcw className="w-3.5 h-3.5" />
                </button>
              </div>
            </div>

            <div className="overflow-auto max-h-[540px]">
              <svg
                width={layout.width * zoom}
                height={layout.height * zoom}
                viewBox={`0 0 ${layout.width} ${layout.height}`}
                className="block"
              >
                {visibleEdges.map((e, i) => {
                  const fromPos = layout.positions.get(e.from)
                  const toPos = layout.positions.get(e.to)
                  if (!fromPos || !toPos) return null
                  const x1 = fromPos.x + 170
                  const y1 = fromPos.y + 22
                  const x2 = toPos.x
                  const y2 = toPos.y + 22
                  const cx = (x1 + x2) / 2
                  const highlighted =
                    !selectedId || (e.from === selectedId || e.to === selectedId)
                  return (
                    <path
                      key={i}
                      d={`M ${x1} ${y1} C ${cx} ${y1}, ${cx} ${y2}, ${x2} ${y2}`}
                      fill="none"
                      stroke={highlighted ? '#0ea5e9' : '#52525b'}
                      strokeOpacity={highlighted ? 0.7 : 0.18}
                      strokeWidth={highlighted && selectedId ? 2 : 1.25}
                    />
                  )
                })}

                {visibleNodes.map((n) => {
                  const pos = layout.positions.get(n.id)
                  if (!pos) return null
                  const isSelected = n.id === selectedId
                  const inBlast = !selectedId || blastSet.has(n.id)
                  const label = n.namespace ? `${n.namespace}/${n.name}` : n.name
                  const shortLabel = label.length > 22 ? `${label.slice(0, 21)}…` : label

                  return (
                    <g
                      key={n.id}
                      transform={`translate(${pos.x}, ${pos.y})`}
                      onClick={() => setSelectedId(isSelected ? null : n.id)}
                      className="cursor-pointer"
                      opacity={inBlast ? 1 : 0.25}
                    >
                      <rect
                        width={170}
                        height={44}
                        rx={6}
                        className={
                          isSelected
                            ? 'fill-sky-500/15 stroke-sky-500'
                            : n.healthy
                              ? 'fill-zinc-900/90 stroke-zinc-700'
                              : 'fill-red-950/60 stroke-red-500'
                        }
                        strokeWidth={isSelected ? 2 : 1}
                      />
                      <circle
                        cx={12}
                        cy={15}
                        r={4}
                        fill={n.healthy ? '#10b981' : '#ef4444'}
                      />
                      <text
                        x={22}
                        y={18}
                        fontSize={10}
                        fontFamily="monospace"
                        fill="#a1a1aa"
                      >
                        {n.kind}
                      </text>
                      <text
                        x={10}
                        y={34}
                        fontSize={11}
                        fontFamily="monospace"
                        fill="#f4f4f5"
                      >
                        {shortLabel}
                      </text>
                    </g>
                  )
                })}
              </svg>
            </div>
          </div>

          {selectedNode && (
            <div className="rounded border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/60 p-3.5 flex flex-wrap items-center justify-between gap-3 text-xs font-mono">
              <div className="space-y-1">
                <div className="flex items-center gap-2">
                  <StatusBadge
                    variant={selectedNode.healthy ? 'healthy' : 'critical'}
                    label={selectedNode.statusLabel ?? (selectedNode.healthy ? 'OK' : 'FAIL')}
                  />
                  <span className="font-semibold">
                    {selectedNode.kind}: {selectedNode.namespace ? `${selectedNode.namespace}/` : ''}
                    {selectedNode.name}
                  </span>
                </div>
                <div className="text-zinc-500">
                  Connected neighbors: {Math.max(0, blastSet.size - 1)}
                </div>
              </div>

              <div className="flex items-center gap-2">
                {selectedNode.kind === 'Pod' && (
                  <Link
                    to="/logs"
                    className="px-2.5 py-1.5 rounded border border-zinc-300 dark:border-zinc-700 hover:bg-zinc-100 dark:hover:bg-zinc-800"
                  >
                    Open Logs
                  </Link>
                )}
                {relatedIncident && (
                  <Link
                    to={`/incidents/${encodeURIComponent(relatedIncident.id)}`}
                    className="px-2.5 py-1.5 rounded bg-sky-600 text-white hover:bg-sky-700"
                  >
                    View Incident
                  </Link>
                )}
              </div>
            </div>
          )}
        </div>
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
                  <span className="text-sky-600 dark:text-sky-400 shrink-0">--[{e.relation}]--&gt;</span>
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
