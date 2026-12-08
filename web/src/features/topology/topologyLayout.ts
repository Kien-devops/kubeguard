import dagre from '@dagrejs/dagre'
import { MarkerType, type Edge, type Node } from '@xyflow/react'
import type { MonitorSnapshot, TopologyEdge, TopologyNode } from '../../types'

export type TopologyPreset = 'traffic' | 'compute' | 'full'

export const SYSTEM_NAMESPACES = new Set([
  'kube-system',
  'kube-public',
  'kube-node-lease',
])

const TRAFFIC_KINDS = new Set([
  'Ingress',
  'Service',
  'Deployment',
  'StatefulSet',
  'DaemonSet',
  'Job',
  'Pod',
])

const COMPUTE_KINDS = new Set(['Node', 'Pod', 'PersistentVolumeClaim'])

const WORKLOAD_KINDS = new Set(['Deployment', 'StatefulSet', 'DaemonSet', 'Job'])

export interface TopologyNodeMeta {
  metricLeft?: string
  metricRight?: string
  subtitle?: string
  restarts?: number
  hasIncident?: boolean
}

export interface TopologyFlowNodeData extends Record<string, unknown> {
  node: TopologyNode
  meta: TopologyNodeMeta
  selected: boolean
  blastRole: 'none' | 'selected' | 'upstream' | 'downstream'
  dimmed: boolean
}

export interface BlastRadiusResult {
  selectedId: string
  upstreamIds: Set<string>
  downstreamIds: Set<string>
  allIds: Set<string>
  edgeKeys: Set<string>
}

export function edgeKey(from: string, to: string, relation: string): string {
  return `${from}->${to}:${relation}`
}

/**
 * Multi-hop BFS blast radius:
 * - upstreamIds: nodes that depend on selectedId (following edges backwards: to -> from)
 * - downstreamIds: nodes that selectedId depends on (following edges forwards: from -> to)
 */
export function computeBlastRadius(
  selectedId: string | null,
  edges: TopologyEdge[],
): BlastRadiusResult | null {
  if (!selectedId) return null

  const outgoing = new Map<string, TopologyEdge[]>()
  const incoming = new Map<string, TopologyEdge[]>()
  for (const e of edges) {
    const out = outgoing.get(e.from) ?? []
    out.push(e)
    outgoing.set(e.from, out)

    const inc = incoming.get(e.to) ?? []
    inc.push(e)
    incoming.set(e.to, inc)
  }

  const downstreamIds = new Set<string>()
  const upstreamIds = new Set<string>()
  const edgeKeys = new Set<string>()

  // Forward BFS (dependencies / root causes)
  const downQueue: string[] = [selectedId]
  const downVisited = new Set<string>([selectedId])
  while (downQueue.length > 0) {
    const cur = downQueue.shift()!
    for (const e of outgoing.get(cur) ?? []) {
      edgeKeys.add(edgeKey(e.from, e.to, e.relation))
      if (!downVisited.has(e.to)) {
        downVisited.add(e.to)
        downstreamIds.add(e.to)
        downQueue.push(e.to)
      }
    }
  }

  // Backward BFS (affected upstream resources)
  const upQueue: string[] = [selectedId]
  const upVisited = new Set<string>([selectedId])
  while (upQueue.length > 0) {
    const cur = upQueue.shift()!
    for (const e of incoming.get(cur) ?? []) {
      edgeKeys.add(edgeKey(e.from, e.to, e.relation))
      if (!upVisited.has(e.from)) {
        upVisited.add(e.from)
        upstreamIds.add(e.from)
        upQueue.push(e.from)
      }
    }
  }

  const allIds = new Set<string>([selectedId, ...upstreamIds, ...downstreamIds])
  return { selectedId, upstreamIds, downstreamIds, allIds, edgeKeys }
}

export interface FilterTopologyOptions {
  preset: TopologyPreset
  namespace: string
  hideSystem: boolean
  onlyUnhealthy: boolean
  kindFilter: string
}

export function filterTopologyGraph(
  snapshot: MonitorSnapshot,
  options: FilterTopologyOptions,
): { nodes: TopologyNode[]; edges: TopologyEdge[] } {
  const rawNodes = snapshot.topology.nodes
  const rawEdges = snapshot.topology.edges

  // 1. Apply preset kind filtering (with ReplicaSet collapse for 'traffic' preset)
  let workingNodes = rawNodes
  let workingEdges = rawEdges

  if (options.preset === 'traffic') {
    const rsToWorkload = new Map<string, string[]>()
    const rsToPods = new Map<string, string[]>()

    for (const e of rawEdges) {
      const fromNode = rawNodes.find((n) => n.id === e.from)
      const toNode = rawNodes.find((n) => n.id === e.to)
      if (fromNode && toNode && WORKLOAD_KINDS.has(fromNode.kind) && toNode.kind === 'ReplicaSet') {
        const list = rsToWorkload.get(toNode.id) ?? []
        list.push(fromNode.id)
        rsToWorkload.set(toNode.id, list)
      }
      if (fromNode && toNode && fromNode.kind === 'ReplicaSet' && toNode.kind === 'Pod') {
        const list = rsToPods.get(fromNode.id) ?? []
        list.push(toNode.id)
        rsToPods.set(fromNode.id, list)
      }
    }

    const syntheticEdges: TopologyEdge[] = []
    const seenSynthetic = new Set<string>()
    for (const [rsId, workloads] of rsToWorkload.entries()) {
      const pods = rsToPods.get(rsId) ?? []
      for (const wId of workloads) {
        for (const pId of pods) {
          const k = edgeKey(wId, pId, 'manages')
          if (!seenSynthetic.has(k)) {
            seenSynthetic.add(k)
            syntheticEdges.push({ from: wId, to: pId, relation: 'manages' })
          }
        }
      }
    }

    workingNodes = rawNodes.filter((n) => TRAFFIC_KINDS.has(n.kind))
    const keepIds = new Set(workingNodes.map((n) => n.id))
    workingEdges = [
      ...rawEdges.filter((e) => keepIds.has(e.from) && keepIds.has(e.to)),
      ...syntheticEdges.filter((e) => keepIds.has(e.from) && keepIds.has(e.to)),
    ]
  } else if (options.preset === 'compute') {
    workingNodes = rawNodes.filter((n) => COMPUTE_KINDS.has(n.kind))
    const keepIds = new Set(workingNodes.map((n) => n.id))
    workingEdges = rawEdges.filter((e) => keepIds.has(e.from) && keepIds.has(e.to))
  }

  // 2. Namespace & hideSystem filter (cluster-scoped Nodes are kept if linked to a visible node or no ns filter)
  const namespacedNodes = workingNodes.filter((n) => {
    if (n.kind === 'Node') return true
    if (options.namespace !== 'all' && n.namespace !== options.namespace) return false
    if (options.hideSystem && n.namespace && SYSTEM_NAMESPACES.has(n.namespace)) return false
    return true
  })

  const nonNodeIds = new Set(namespacedNodes.filter((n) => n.kind !== 'Node').map((n) => n.id))
  const linkedNodeIds = new Set<string>()
  for (const e of workingEdges) {
    if (nonNodeIds.has(e.from)) linkedNodeIds.add(e.to)
    if (nonNodeIds.has(e.to)) linkedNodeIds.add(e.from)
  }

  let filteredNodes = namespacedNodes.filter((n) => {
    if (n.kind !== 'Node') return true
    if (options.namespace === 'all' && !options.hideSystem) return true
    return linkedNodeIds.has(n.id) || !n.healthy
  })

  if (options.kindFilter !== 'all') {
    filteredNodes = filteredNodes.filter((n) => n.kind === options.kindFilter)
  }

  const filteredIds = new Set(filteredNodes.map((n) => n.id))
  let filteredEdges = workingEdges.filter((e) => filteredIds.has(e.from) && filteredIds.has(e.to))

  // 3. Unhealthy-only filter: keep unhealthy nodes + their multi-hop blast radius so context isn't lost
  if (options.onlyUnhealthy) {
    const keepUnhealthyChain = new Set<string>()
    for (const n of filteredNodes) {
      if (!n.healthy) {
        const blast = computeBlastRadius(n.id, filteredEdges)
        if (blast) {
          for (const id of blast.allIds) keepUnhealthyChain.add(id)
        } else {
          keepUnhealthyChain.add(n.id)
        }
      }
    }
    filteredNodes = filteredNodes.filter((n) => keepUnhealthyChain.has(n.id))
    const finalIds = new Set(filteredNodes.map((n) => n.id))
    filteredEdges = filteredEdges.filter((e) => finalIds.has(e.from) && finalIds.has(e.to))
  }

  return { nodes: filteredNodes, edges: filteredEdges }
}

export function enrichNodeMeta(
  node: TopologyNode,
  snapshot: MonitorSnapshot,
): TopologyNodeMeta {
  const hasIncident = snapshot.incidents.some((inc) =>
    inc.relatedResources.some(
      (r) =>
        r.kind === node.kind &&
        r.name === node.name &&
        (r.namespace ?? '') === (node.namespace ?? ''),
    ),
  )

  switch (node.kind) {
    case 'Pod': {
      const pod = snapshot.pods.find(
        (p) => p.name === node.name && p.namespace === (node.namespace ?? ''),
      )
      if (!pod) return { hasIncident }
      const usage =
        pod.cpuUsage || pod.memoryUsage
          ? [pod.cpuUsage, pod.memoryUsage].filter(Boolean).join(' · ')
          : `${pod.ready} ready`
      return {
        subtitle: pod.nodeName ? `on ${pod.nodeName}` : pod.phase,
        metricLeft: usage,
        metricRight: `${pod.restarts}r`,
        restarts: pod.restarts,
        hasIncident,
      }
    }
    case 'Deployment':
    case 'StatefulSet':
    case 'DaemonSet':
    case 'Job': {
      const wl = snapshot.workloads.find(
        (w) =>
          w.kind === node.kind &&
          w.name === node.name &&
          w.namespace === (node.namespace ?? ''),
      )
      if (!wl) return { hasIncident }
      return {
        subtitle: wl.issue ? wl.issue : wl.healthy ? 'Healthy' : 'Degraded',
        metricLeft: `${wl.ready}/${wl.desired} ready`,
        hasIncident,
      }
    }
    case 'Service': {
      const svc = snapshot.services.find(
        (s) => s.name === node.name && s.namespace === (node.namespace ?? ''),
      )
      if (!svc) return { hasIncident }
      return {
        subtitle: `${svc.serviceType} · ${svc.clusterIp}`,
        metricLeft: `${svc.readyEndpoints} ep`,
        hasIncident,
      }
    }
    case 'Ingress': {
      const ing = snapshot.ingresses.find(
        (i) => i.name === node.name && i.namespace === (node.namespace ?? ''),
      )
      if (!ing) return { hasIncident }
      return {
        subtitle: ing.hosts[0] ?? 'no host',
        metricLeft:
          ing.probeStatus !== undefined
            ? `HTTP ${ing.probeStatus} · ${ing.probeLatencyMs ?? 0}ms`
            : `${ing.backendServices.length} svc`,
        metricRight: ing.hosts[0] ? ing.hosts[0].split('.')[0] : undefined,
        hasIncident,
      }
    }
    case 'Node': {
      const n = snapshot.nodes.find((item) => item.name === node.name)
      if (!n) return { hasIncident }
      return {
        subtitle: n.conditions.length > 0 ? n.conditions.join(', ') : 'Ready',
        metricLeft: n.cpuUsage ? `CPU ${n.cpuUsage}` : `${n.cpuAllocatable} CPU`,
        metricRight: n.memoryUsage ? n.memoryUsage : n.memoryAllocatable,
        hasIncident,
      }
    }
    case 'PersistentVolumeClaim': {
      const pvc = snapshot.pvcs.find(
        (p) => p.name === node.name && p.namespace === (node.namespace ?? ''),
      )
      if (!pvc) return { hasIncident }
      return {
        subtitle: pvc.storageClass ?? 'default sc',
        metricLeft: pvc.phase,
        metricRight: pvc.capacity,
        hasIncident,
      }
    }
    default:
      return {
        subtitle: node.statusLabel,
        hasIncident,
      }
  }
}

const NODE_WIDTH = 228
const NODE_HEIGHT = 76

export function buildReactFlowElements(
  nodes: TopologyNode[],
  edges: TopologyEdge[],
  snapshot: MonitorSnapshot,
  selectedId: string | null,
  blast: BlastRadiusResult | null,
  isDark: boolean,
): { flowNodes: Node<TopologyFlowNodeData>[]; flowEdges: Edge[] } {
  const g = new dagre.graphlib.Graph()
  g.setDefaultEdgeLabel(() => ({}))
  g.setGraph({
    rankdir: 'LR',
    nodesep: 24,
    ranksep: 88,
    marginx: 32,
    marginy: 32,
  })

  // Sort nodes deterministically by namespace + kind + name for stable layout
  const sortedNodes = [...nodes].sort((a, b) => {
    const nsCmp = (a.namespace ?? '').localeCompare(b.namespace ?? '')
    if (nsCmp !== 0) return nsCmp
    const kindCmp = a.kind.localeCompare(b.kind)
    if (kindCmp !== 0) return kindCmp
    return a.name.localeCompare(b.name)
  })

  for (const n of sortedNodes) {
    g.setNode(n.id, { width: NODE_WIDTH, height: NODE_HEIGHT })
  }

  for (const e of edges) {
    if (g.hasNode(e.from) && g.hasNode(e.to)) {
      g.setEdge(e.from, e.to)
    }
  }

  dagre.layout(g)

  const nodeMap = new Map(sortedNodes.map((n) => [n.id, n]))

  const flowNodes: Node<TopologyFlowNodeData>[] = sortedNodes.map((n) => {
    const pos = g.node(n.id)
    const isSelected = n.id === selectedId
    let blastRole: TopologyFlowNodeData['blastRole'] = 'none'
    if (blast) {
      if (isSelected) blastRole = 'selected'
      else if (blast.upstreamIds.has(n.id)) blastRole = 'upstream'
      else if (blast.downstreamIds.has(n.id)) blastRole = 'downstream'
    }
    const dimmed = Boolean(blast && !blast.allIds.has(n.id))

    return {
      id: n.id,
      type: 'topologyNode',
      position: {
        x: (pos?.x ?? 0) - NODE_WIDTH / 2,
        y: (pos?.y ?? 0) - NODE_HEIGHT / 2,
      },
      data: {
        node: n,
        meta: enrichNodeMeta(n, snapshot),
        selected: isSelected,
        blastRole,
        dimmed,
      },
    }
  })

  const flowEdges: Edge[] = edges.map((e, idx) => {
    const key = edgeKey(e.from, e.to, e.relation)
    const inBlast = blast ? blast.edgeKeys.has(key) : false
    const fromNode = nodeMap.get(e.from)
    const toNode = nodeMap.get(e.to)
    const isUnhealthyPath = Boolean((fromNode && !fromNode.healthy) || (toNode && !toNode.healthy))

    let stroke = isDark ? '#52525b' : '#a1a1aa'
    let opacity = 0.65
    let strokeWidth = 1.4

    if (blast) {
      if (inBlast) {
        stroke = isUnhealthyPath ? '#ef4444' : '#0ea5e9'
        opacity = 0.95
        strokeWidth = 2.2
      } else {
        opacity = 0.12
        strokeWidth = 1
      }
    } else if (isUnhealthyPath) {
      stroke = '#ef4444'
      opacity = 0.85
      strokeWidth = 1.8
    }

    return {
      id: `e-${idx}-${e.from}-${e.to}-${e.relation}`,
      source: e.from,
      target: e.to,
      type: 'smoothstep',
      animated: inBlast || isUnhealthyPath,
      label: inBlast ? e.relation : undefined,
      labelStyle: {
        fontSize: 10,
        fontFamily: 'ui-monospace, SFMono-Regular, Menlo, monospace',
        fill: isDark ? '#e4e4e7' : '#27272a',
      },
      labelBgStyle: {
        fill: isDark ? '#18181b' : '#ffffff',
        fillOpacity: 0.92,
      },
      labelBgPadding: [4, 2] as [number, number],
      labelBgBorderRadius: 4,
      markerEnd: {
        type: MarkerType.ArrowClosed,
        width: 14,
        height: 14,
        color: stroke,
      },
      style: {
        stroke,
        strokeOpacity: opacity,
        strokeWidth,
      },
    }
  })

  return { flowNodes, flowEdges }
}
