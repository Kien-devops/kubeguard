import { memo } from 'react'
import { Handle, Position, type Node, type NodeProps } from '@xyflow/react'
import {
  Box,
  Cpu,
  FileCode2,
  Globe,
  HardDrive,
  KeyRound,
  Layers,
  Network,
  Server,
} from 'lucide-react'
import type { TopologyFlowNodeData } from './topologyLayout'

function kindIcon(kind: string) {
  const cls = 'w-3.5 h-3.5 shrink-0'
  switch (kind) {
    case 'Ingress':
      return <Globe className={cls} />
    case 'Service':
      return <Network className={cls} />
    case 'Deployment':
    case 'StatefulSet':
    case 'DaemonSet':
    case 'Job':
    case 'ReplicaSet':
      return <Layers className={cls} />
    case 'Pod':
      return <Box className={cls} />
    case 'Node':
      return <Server className={cls} />
    case 'PersistentVolumeClaim':
      return <HardDrive className={cls} />
    case 'ConfigMap':
      return <FileCode2 className={cls} />
    case 'Secret':
      return <KeyRound className={cls} />
    default:
      return <Cpu className={cls} />
  }
}

function shortKind(kind: string): string {
  switch (kind) {
    case 'PersistentVolumeClaim':
      return 'PVC'
    case 'Deployment':
      return 'Deploy'
    case 'StatefulSet':
      return 'Sts'
    case 'DaemonSet':
      return 'DS'
    case 'ReplicaSet':
      return 'RS'
    case 'ConfigMap':
      return 'CM'
    default:
      return kind
  }
}

type TopologyFlowNode = Node<TopologyFlowNodeData, 'topologyNode'>

export const TopologyNodeCard = memo(function TopologyNodeCard({
  data,
}: NodeProps<TopologyFlowNode>) {
  const { node, meta, selected, blastRole, dimmed } = data

  const borderClass = selected
    ? 'border-sky-500 ring-2 ring-sky-500/30'
    : !node.healthy
      ? 'border-red-500/80 dark:border-red-500/70'
      : blastRole === 'upstream'
        ? 'border-amber-500/70'
        : blastRole === 'downstream'
          ? 'border-sky-500/60'
          : 'border-zinc-200 dark:border-zinc-800 hover:border-zinc-400 dark:hover:border-zinc-600'

  const statusBarClass = !node.healthy
    ? 'bg-red-500'
    : meta.restarts && meta.restarts > 0
      ? 'bg-amber-500'
      : 'bg-emerald-500'

  return (
    <div
      className={`relative w-[228px] rounded-md border bg-white dark:bg-zinc-900 text-zinc-900 dark:text-zinc-100 transition-opacity select-none overflow-hidden ${borderClass} ${
        dimmed ? 'opacity-20' : 'opacity-100'
      }`}
    >
      <Handle
        type="target"
        position={Position.Left}
        className="!w-1.5 !h-1.5 !bg-zinc-400 dark:!bg-zinc-600 !border-0"
      />
      <Handle
        type="source"
        position={Position.Right}
        className="!w-1.5 !h-1.5 !bg-zinc-400 dark:!bg-zinc-600 !border-0"
      />

      {/* Left health status rail */}
      <div className={`absolute left-0 top-0 bottom-0 w-1 ${statusBarClass}`} />

      <div className="pl-3 pr-2.5 py-2 space-y-1">
        {/* Top row: Kind icon + short kind + namespace */}
        <div className="flex items-center justify-between gap-1.5 text-[10px] font-mono">
          <span className="inline-flex items-center gap-1 text-zinc-500 dark:text-zinc-400 min-w-0">
            {kindIcon(node.kind)}
            <span className="uppercase tracking-wider font-medium">{shortKind(node.kind)}</span>
          </span>
          <div className="flex items-center gap-1 min-w-0">
            {node.namespace && (
              <span className="px-1 py-0.2 rounded bg-zinc-100 dark:bg-zinc-800 text-zinc-600 dark:text-zinc-400 truncate max-w-[92px]">
                {node.namespace}
              </span>
            )}
            {meta.hasIncident && (
              <span
                className="w-1.5 h-1.5 rounded-full bg-red-500 shrink-0"
                title="Linked to active incident"
              />
            )}
          </div>
        </div>

        {/* Name */}
        <div
          className="text-xs font-mono font-semibold text-zinc-900 dark:text-zinc-100 truncate"
          title={node.namespace ? `${node.namespace}/${node.name}` : node.name}
        >
          {node.name}
        </div>

        {/* Bottom metadata strip */}
        <div className="flex items-center justify-between gap-2 text-[10px] font-mono text-zinc-500 dark:text-zinc-400 tabular-nums">
          <span className="truncate">{meta.metricLeft ?? meta.subtitle ?? (node.healthy ? 'OK' : 'Issue')}</span>
          {meta.metricRight && (
            <span
              className={`shrink-0 ${
                meta.restarts && meta.restarts > 0
                  ? 'text-amber-600 dark:text-amber-400 font-medium'
                  : ''
              }`}
            >
              {meta.metricRight}
            </span>
          )}
        </div>
      </div>
    </div>
  )
})
