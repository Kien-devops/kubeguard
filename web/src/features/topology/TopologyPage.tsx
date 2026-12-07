import '@xyflow/react/dist/style.css'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { useSearchParams } from 'react-router-dom'
import {
  Background,
  BackgroundVariant,
  Controls,
  MiniMap,
  ReactFlow,
  ReactFlowProvider,
  useReactFlow,
  type Node,
} from '@xyflow/react'
import { AlertCircle, Maximize2, RotateCcw, Search } from 'lucide-react'
import { EmptyState } from '../../components/Skeleton'
import { StatusBadge } from '../../components/StatusBadge'
import { useNamespace } from '../../hooks/useNamespace'
import type { MonitorSnapshot } from '../../types'
import { TopologyInspector } from './TopologyInspector'
import { TopologyNodeCard } from './TopologyNodeCard'
import {
  buildReactFlowElements,
  computeBlastRadius,
  filterTopologyGraph,
  type TopologyFlowNodeData,
  type TopologyPreset,
} from './topologyLayout'

const NODE_TYPES = {
  topologyNode: TopologyNodeCard,
}

function isDarkMode(): boolean {
  return typeof document !== 'undefined' && document.documentElement.classList.contains('dark')
}

function TopologyCanvas({ snapshot }: { snapshot: MonitorSnapshot }) {
  const [searchParams, setSearchParams] = useSearchParams()
  const { namespace: globalNs } = useNamespace()
  const { fitView, setCenter, getNode } = useReactFlow()

  const initialPreset = (searchParams.get('preset') as TopologyPreset | null) ?? 'traffic'
  const [preset, setPreset] = useState<TopologyPreset>(
    initialPreset === 'compute' || initialPreset === 'full' ? initialPreset : 'traffic',
  )
  const [viewMode, setViewMode] = useState<'graph' | 'list'>('graph')
  const [kindFilter, setKindFilter] = useState('all')
  const [hideSystem, setHideSystem] = useState(true)
  const [onlyUnhealthy, setOnlyUnhealthy] = useState(false)
  const [searchQuery, setSearchQuery] = useState('')
  const [selectedId, setSelectedId] = useState<string | null>(() => searchParams.get('focus'))
  const [dark, setDark] = useState<boolean>(isDarkMode)
  const lastLayoutKeyRef = useRef<string>('')

  // Track theme class changes on <html>
  useEffect(() => {
    const observer = new MutationObserver(() => setDark(isDarkMode()))
    observer.observe(document.documentElement, { attributes: true, attributeFilter: ['class'] })
    return () => observer.disconnect()
  }, [])

  // Sync deep-link ?focus= param
  const focusParam = searchParams.get('focus')
  useEffect(() => {
    if (focusParam) {
      setSelectedId(focusParam)
      setHideSystem(false)
    }
  }, [focusParam])

  const effectiveNs = searchParams.get('ns') ?? globalNs

  const { nodes: visibleNodes, edges: visibleEdges } = useMemo(
    () =>
      filterTopologyGraph(snapshot, {
        preset,
        namespace: effectiveNs,
        hideSystem,
        onlyUnhealthy,
        kindFilter,
      }),
    [snapshot, preset, effectiveNs, hideSystem, onlyUnhealthy, kindFilter],
  )

  const kinds = useMemo(() => {
    const set = new Set(snapshot.topology.nodes.map((n) => n.kind))
    return ['all', ...Array.from(set).sort()]
  }, [snapshot.topology.nodes])

  const blast = useMemo(
    () => computeBlastRadius(selectedId, visibleEdges),
    [selectedId, visibleEdges],
  )

  const { flowNodes, flowEdges } = useMemo(
    () => buildReactFlowElements(visibleNodes, visibleEdges, snapshot, selectedId, blast, dark),
    [visibleNodes, visibleEdges, snapshot, selectedId, blast, dark],
  )

  const unhealthyNodes = useMemo(
    () => visibleNodes.filter((n) => !n.healthy),
    [visibleNodes],
  )

  const searchMatches = useMemo(() => {
    const q = searchQuery.trim().toLowerCase()
    if (!q) return []
    return visibleNodes
      .filter((n) => `${n.kind} ${n.namespace ?? ''} ${n.name}`.toLowerCase().includes(q))
      .slice(0, 8)
  }, [searchQuery, visibleNodes])

  const focusNodeById = useCallback(
    (id: string) => {
      setSelectedId(id)
      requestAnimationFrame(() => {
        const rfNode = getNode(id)
        if (rfNode) {
          setCenter(rfNode.position.x + 114, rfNode.position.y + 38, {
            zoom: 1.05,
            duration: 280,
          })
        }
      })
    },
    [getNode, setCenter],
  )

  // Auto fitView when preset/filter changes or initial graph loads
  const layoutKey = `${preset}|${effectiveNs}|${hideSystem}|${onlyUnhealthy}|${kindFilter}|${visibleNodes.length}`
  useEffect(() => {
    if (viewMode !== 'graph' || flowNodes.length === 0) return
    if (lastLayoutKeyRef.current !== layoutKey) {
      lastLayoutKeyRef.current = layoutKey
      requestAnimationFrame(() => {
        if (focusParam && getNode(focusParam)) {
          focusNodeById(focusParam)
        } else {
          fitView({ padding: 0.16, duration: 220, maxZoom: 1.15 })
        }
      })
    }
  }, [layoutKey, viewMode, flowNodes.length, fitView, focusParam, getNode, focusNodeById])

  const handleZoomToUnhealthy = () => {
    if (unhealthyNodes.length === 0) return
    focusNodeById(unhealthyNodes[0].id)
  }

  const handleReset = () => {
    setSelectedId(null)
    setSearchQuery('')
    if (searchParams.has('focus') || searchParams.has('ns')) {
      const next = new URLSearchParams(searchParams)
      next.delete('focus')
      next.delete('ns')
      setSearchParams(next, { replace: true })
    }
    fitView({ padding: 0.16, duration: 220, maxZoom: 1.15 })
  }

  const selectedNode = visibleNodes.find((n) => n.id === selectedId) ?? null

  const onNodeClick = useCallback(
    (_event: React.MouseEvent, node: Node<TopologyFlowNodeData>) => {
      setSelectedId((prev) => (prev === node.id ? null : node.id))
    },
    [],
  )

  return (
    <div className="space-y-3">
      {/* Compact Operations Toolbar */}
      <div className="flex flex-wrap items-center justify-between gap-2.5">
        <div className="flex flex-wrap items-center gap-2">
          <h1 className="text-sm font-semibold tracking-tight mr-1">Topology</h1>

          {/* View Presets */}
          <div className="inline-flex rounded-md border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 p-0.5 text-xs font-mono">
            {(
              [
                { id: 'traffic', label: 'Traffic Flow' },
                { id: 'compute', label: 'Compute' },
                { id: 'full', label: 'Full' },
              ] as const
            ).map((p) => (
              <button
                key={p.id}
                type="button"
                onClick={() => setPreset(p.id)}
                className={`px-2.5 py-1 rounded text-[11px] transition-colors ${
                  preset === p.id
                    ? 'bg-zinc-900 text-white dark:bg-zinc-100 dark:text-zinc-900 font-medium'
                    : 'text-zinc-600 dark:text-zinc-400 hover:text-zinc-900 dark:hover:text-zinc-100'
                }`}
              >
                {p.label}
              </button>
            ))}
          </div>

          {/* Graph / List Switch */}
          <div className="inline-flex rounded-md border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 p-0.5 text-xs font-mono">
            <button
              type="button"
              onClick={() => setViewMode('graph')}
              className={`px-2 py-1 rounded text-[11px] ${
                viewMode === 'graph'
                  ? 'bg-sky-500/15 text-sky-700 dark:text-sky-300 font-medium'
                  : 'text-zinc-500 hover:text-zinc-900 dark:hover:text-zinc-200'
              }`}
            >
              Graph
            </button>
            <button
              type="button"
              onClick={() => setViewMode('list')}
              className={`px-2 py-1 rounded text-[11px] ${
                viewMode === 'list'
                  ? 'bg-sky-500/15 text-sky-700 dark:text-sky-300 font-medium'
                  : 'text-zinc-500 hover:text-zinc-900 dark:hover:text-zinc-200'
              }`}
            >
              List
            </button>
          </div>
        </div>

        {/* Search & Filters */}
        <div className="flex flex-wrap items-center gap-2">
          <div className="relative">
            <Search className="w-3.5 h-3.5 text-zinc-400 absolute left-2.5 top-1/2 -translate-y-1/2 pointer-events-none" />
            <input
              type="search"
              value={searchQuery}
              onChange={(e) => setSearchQuery(e.target.value)}
              placeholder="Jump to node..."
              className="pl-8 pr-2.5 py-1.5 w-44 sm:w-52 rounded-md border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 text-xs font-mono focus:outline-none focus:border-sky-500"
            />
            {searchMatches.length > 0 && (
              <div className="absolute right-0 mt-1 w-72 rounded-md border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-950 shadow-lg z-30 py-1 max-h-60 overflow-y-auto">
                {searchMatches.map((m) => (
                  <button
                    key={m.id}
                    type="button"
                    onClick={() => {
                      focusNodeById(m.id)
                      setSearchQuery('')
                    }}
                    className="w-full px-3 py-1.5 text-left hover:bg-zinc-100 dark:hover:bg-zinc-800 flex items-center justify-between gap-2 text-xs font-mono"
                  >
                    <span className="truncate">
                      <span className="text-zinc-400">{m.kind}:</span>{' '}
                      {m.namespace ? `${m.namespace}/` : ''}
                      {m.name}
                    </span>
                    <span
                      className={`w-1.5 h-1.5 rounded-full shrink-0 ${
                        m.healthy ? 'bg-emerald-500' : 'bg-red-500'
                      }`}
                    />
                  </button>
                ))}
              </div>
            )}
          </div>

          <select
            value={kindFilter}
            onChange={(e) => setKindFilter(e.target.value)}
            className="px-2 py-1.5 rounded-md border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 text-xs font-mono"
          >
            {kinds.map((k) => (
              <option key={k} value={k}>
                {k === 'all' ? 'Kind: All' : k}
              </option>
            ))}
          </select>

          <label className="inline-flex items-center gap-1.5 text-[11px] font-mono px-2 py-1.5 rounded-md border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 cursor-pointer select-none">
            <input
              type="checkbox"
              checked={hideSystem}
              onChange={(e) => setHideSystem(e.target.checked)}
              className="rounded border-zinc-400"
            />
            Hide system
          </label>

          <label className="inline-flex items-center gap-1.5 text-[11px] font-mono px-2 py-1.5 rounded-md border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 cursor-pointer select-none">
            <input
              type="checkbox"
              checked={onlyUnhealthy}
              onChange={(e) => setOnlyUnhealthy(e.target.checked)}
              className="rounded border-zinc-400"
            />
            Unhealthy
          </label>

          {unhealthyNodes.length > 0 && viewMode === 'graph' && (
            <button
              type="button"
              onClick={handleZoomToUnhealthy}
              className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-md border border-red-500/40 bg-red-500/10 text-red-700 dark:text-red-300 hover:bg-red-500/20 text-[11px] font-mono"
            >
              <AlertCircle className="w-3.5 h-3.5" />
              {unhealthyNodes.length} Issue{unhealthyNodes.length > 1 ? 's' : ''}
            </button>
          )}
        </div>
      </div>

      {/* Main Content */}
      {snapshot.topology.nodes.length === 0 ? (
        <EmptyState title="No topology graph yet" description="Waiting for cluster snapshot." />
      ) : visibleNodes.length === 0 ? (
        <EmptyState
          title="No matching topology nodes"
          description="Try disabling 'Hide system', switching presets, or selecting 'ns: all' in the header."
        />
      ) : viewMode === 'graph' ? (
        <div className="rounded-lg border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-950 overflow-hidden flex flex-col lg:flex-row">
          {/* Interactive Canvas */}
          <div className="flex-1 flex flex-col min-w-0">
            <div className="h-[calc(100vh-192px)] min-h-[480px] w-full relative">
              <ReactFlow
                nodes={flowNodes}
                edges={flowEdges}
                nodeTypes={NODE_TYPES}
                onNodeClick={onNodeClick}
                onPaneClick={() => setSelectedId(null)}
                minZoom={0.2}
                maxZoom={2}
                fitView
                fitViewOptions={{ padding: 0.16, maxZoom: 1.15 }}
                proOptions={{ hideAttribution: true }}
              >
                <Background
                  variant={BackgroundVariant.Dots}
                  gap={18}
                  size={1}
                  color={dark ? '#27272a' : '#d4d4d8'}
                />
                <Controls showInteractive={false} />
                <MiniMap
                  pannable
                  zoomable
                  nodeColor={(n) => {
                    const data = n.data as TopologyFlowNodeData | undefined
                    if (!data) return '#71717a'
                    if (data.selected) return '#0ea5e9'
                    return data.node.healthy ? '#10b981' : '#ef4444'
                  }}
                  maskColor={dark ? 'rgba(9, 9, 11, 0.72)' : 'rgba(244, 244, 245, 0.72)'}
                />
              </ReactFlow>

              {/* Floating Top-Right Canvas Actions */}
              <div className="absolute top-3 right-3 z-10 flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={() => fitView({ padding: 0.16, duration: 220, maxZoom: 1.15 })}
                  className="inline-flex items-center gap-1 px-2 py-1 rounded-md border border-zinc-200 dark:border-zinc-800 bg-white/95 dark:bg-zinc-900/95 text-[11px] font-mono text-zinc-700 dark:text-zinc-300 hover:bg-zinc-100 dark:hover:bg-zinc-800"
                  title="Fit graph to viewport"
                >
                  <Maximize2 className="w-3 h-3" /> Fit
                </button>
                <button
                  type="button"
                  onClick={handleReset}
                  className="inline-flex items-center gap-1 px-2 py-1 rounded-md border border-zinc-200 dark:border-zinc-800 bg-white/95 dark:bg-zinc-900/95 text-[11px] font-mono text-zinc-700 dark:text-zinc-300 hover:bg-zinc-100 dark:hover:bg-zinc-800"
                  title="Reset selection and view"
                >
                  <RotateCcw className="w-3 h-3" /> Reset
                </button>
              </div>
            </div>

            {/* Bottom Legend & Stats Bar */}
            <div className="px-3.5 py-2 border-t border-zinc-200 dark:border-zinc-800 bg-zinc-50/80 dark:bg-zinc-900/50 flex flex-wrap items-center justify-between gap-2 text-[11px] font-mono text-zinc-500 dark:text-zinc-400 tabular-nums">
              <div className="flex items-center gap-3">
                <span>
                  {visibleNodes.length} nodes · {visibleEdges.length} edges
                </span>
                {blast && (
                  <span className="text-sky-600 dark:text-sky-400">
                    Blast radius: {blast.upstreamIds.size} upstream · {blast.downstreamIds.size}{' '}
                    downstream
                  </span>
                )}
              </div>
              <div className="flex items-center gap-3">
                <span className="inline-flex items-center gap-1.5">
                  <span className="w-2 h-2 rounded-full bg-emerald-500" /> Healthy
                </span>
                <span className="inline-flex items-center gap-1.5">
                  <span className="w-2 h-2 rounded-full bg-amber-500" /> Restarts / Upstream
                </span>
                <span className="inline-flex items-center gap-1.5">
                  <span className="w-2 h-2 rounded-full bg-red-500" /> Unhealthy
                </span>
              </div>
            </div>
          </div>

          {/* Slide-over Inspector Drawer */}
          {selectedNode && (
            <TopologyInspector
              node={selectedNode}
              snapshot={snapshot}
              blast={blast}
              allVisibleNodes={visibleNodes}
              onSelectNode={focusNodeById}
              onClose={() => setSelectedId(null)}
            />
          )}
        </div>
      ) : (
        <div className="grid grid-cols-1 lg:grid-cols-2 gap-4">
          <div className="rounded-lg border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/60 p-4 space-y-2 max-h-[600px] overflow-y-auto">
            <h2 className="text-xs font-mono uppercase tracking-wider text-zinc-500">
              Nodes ({visibleNodes.length})
            </h2>
            <div className="space-y-1.5">
              {visibleNodes.map((n) => (
                <button
                  key={n.id}
                  type="button"
                  onClick={() => {
                    setViewMode('graph')
                    setTimeout(() => focusNodeById(n.id), 60)
                  }}
                  className="w-full text-left px-3 py-2 rounded-md border border-zinc-200 dark:border-zinc-800 hover:border-sky-500/50 flex items-center justify-between gap-2 text-xs font-mono"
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
                </button>
              ))}
            </div>
          </div>

          <div className="rounded-lg border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/60 p-4 space-y-2 max-h-[600px] overflow-y-auto">
            <h2 className="text-xs font-mono uppercase tracking-wider text-zinc-500">
              Dependency Edges ({visibleEdges.length})
            </h2>
            <div className="space-y-1.5 text-xs font-mono">
              {visibleEdges.map((e, i) => (
                <div
                  key={i}
                  className="px-3 py-2 rounded-md border border-zinc-200 dark:border-zinc-800 flex items-center justify-between gap-2"
                >
                  <span className="truncate">{e.from}</span>
                  <span className="text-sky-600 dark:text-sky-400 shrink-0">
                    --[{e.relation}]--&gt;
                  </span>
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

export function TopologyPage({ snapshot }: { snapshot: MonitorSnapshot }) {
  return (
    <ReactFlowProvider>
      <TopologyCanvas snapshot={snapshot} />
    </ReactFlowProvider>
  )
}
