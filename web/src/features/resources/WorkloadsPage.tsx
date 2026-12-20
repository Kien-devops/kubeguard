import { useMemo, useState } from 'react'
import { ResourceDrawer, type ResourceDrawerTarget } from '../../components/ResourceDrawer'
import { EmptyState } from '../../components/Skeleton'
import { StatusBadge } from '../../components/StatusBadge'
import { VirtualTable } from '../../components/VirtualTable'
import { useNamespace } from '../../hooks/useNamespace'
import type { MonitorSnapshot, PodSummary, WorkloadSummary } from '../../types'

export function WorkloadsPage({ snapshot }: { snapshot: MonitorSnapshot }) {
  const { namespace } = useNamespace()
  const [tab, setTab] = useState<'workloads' | 'pods'>('workloads')
  const [search, setSearch] = useState('')
  const [drawerTarget, setDrawerTarget] = useState<ResourceDrawerTarget | null>(null)
  const q = search.trim().toLowerCase()

  const workloads = useMemo(
    () =>
      snapshot.workloads.filter((w) => {
        if (namespace !== 'all' && w.namespace !== namespace) return false
        return !q ? true : `${w.kind} ${w.namespace} ${w.name}`.toLowerCase().includes(q)
      }),
    [snapshot.workloads, namespace, q],
  )

  const pods = useMemo(
    () =>
      snapshot.pods.filter((p) => {
        if (namespace !== 'all' && p.namespace !== namespace) return false
        return !q
          ? true
          : `${p.namespace} ${p.name} ${p.phase} ${p.nodeName ?? ''}`.toLowerCase().includes(q)
      }),
    [snapshot.pods, namespace, q],
  )

  const openWorkloadDrawer = (w: WorkloadSummary) => {
    setDrawerTarget({
      kind: w.kind,
      name: w.name,
      namespace: w.namespace,
      healthy: w.healthy,
      statusLabel: w.healthy ? 'Healthy' : 'Degraded',
      topologyId: `${w.kind}:${w.namespace}/${w.name}`,
      topologyPreset: 'traffic',
      canRestart: ['Deployment', 'StatefulSet', 'DaemonSet'].includes(w.kind),
      canScale: w.kind === 'Deployment' || w.kind === 'StatefulSet',
      currentDesired: w.desired,
      details: [
        { label: 'Kind', value: w.kind },
        { label: 'Namespace', value: w.namespace },
        { label: 'Ready / Desired', value: `${w.ready} / ${w.desired}` },
        ...(w.issue ? [{ label: 'Issue', value: w.issue, alert: true }] : []),
      ],
    })
  }

  const openPodDrawer = (p: PodSummary) => {
    setDrawerTarget({
      kind: 'Pod',
      name: p.name,
      namespace: p.namespace,
      healthy: !p.issue,
      statusLabel: p.issue ? 'Issue' : p.phase,
      topologyId: `Pod:${p.namespace}/${p.name}`,
      topologyPreset: 'traffic',
      canDeletePod: Boolean(p.issue),
      restarts: p.restarts,
      containers: p.containers,
      details: [
        { label: 'Phase', value: p.phase },
        { label: 'Ready', value: p.ready },
        { label: 'Restarts', value: String(p.restarts), alert: p.restarts > 0 },
        { label: 'Node', value: p.nodeName ?? 'unscheduled' },
        ...(p.cpuUsage ? [{ label: 'CPU Usage', value: p.cpuUsage }] : []),
        ...(p.memoryUsage ? [{ label: 'Memory Usage', value: p.memoryUsage }] : []),
        { label: 'Owner', value: p.ownerKind && p.ownerName ? `${p.ownerKind}/${p.ownerName}` : '-' },
        { label: 'Containers', value: p.containers.join(', ') || '-' },
        ...(p.initContainers.length > 0
          ? [{ label: 'Init Containers', value: p.initContainers.join(', ') }]
          : []),
        ...(p.pvcRefs.length > 0 ? [{ label: 'PVCs', value: p.pvcRefs.join(', ') }] : []),
        ...(p.issue ? [{ label: 'Issue', value: p.issue, alert: true }] : []),
      ],
    })
  }

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-base font-semibold tracking-tight">Workloads &amp; Pods</h1>
          <p className="text-xs text-zinc-500 dark:text-zinc-400">
            Click any row to inspect runtime details, jump to Topology, stream logs, or trigger safe remediation.
          </p>
        </div>
        <div className="flex items-center gap-2">
          <input
            type="search"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            placeholder="Filter by name, node, phase..."
            className="px-2.5 py-1.5 rounded-md border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 text-xs font-mono w-56 focus:outline-none focus:border-sky-500"
          />
          <button
            type="button"
            onClick={() => setTab('workloads')}
            className={`px-2.5 py-1.5 rounded-md border text-xs font-mono tabular-nums ${
              tab === 'workloads'
                ? 'border-sky-500/40 bg-sky-500/10 text-sky-700 dark:text-sky-300'
                : 'border-zinc-200 dark:border-zinc-800'
            }`}
          >
            Workloads ({workloads.length})
          </button>
          <button
            type="button"
            onClick={() => setTab('pods')}
            className={`px-2.5 py-1.5 rounded-md border text-xs font-mono tabular-nums ${
              tab === 'pods'
                ? 'border-sky-500/40 bg-sky-500/10 text-sky-700 dark:text-sky-300'
                : 'border-zinc-200 dark:border-zinc-800'
            }`}
          >
            Pods ({pods.length})
          </button>
        </div>
      </div>

      {tab === 'workloads' ? (
        workloads.length === 0 ? (
          <EmptyState title="No workloads" description="No workloads match your current filter." />
        ) : (
          <VirtualTable<WorkloadSummary>
            items={workloads}
            rowKey={(w) => `${w.kind}:${w.namespace}/${w.name}`}
            onRowClick={openWorkloadDrawer}
            columns={[
              { key: 'kind', header: 'Kind', render: (w) => <span className="font-mono text-zinc-500">{w.kind}</span> },
              { key: 'ns', header: 'Namespace', render: (w) => <span className="font-mono">{w.namespace}</span> },
              { key: 'name', header: 'Name', render: (w) => <span className="font-mono font-medium">{w.name}</span> },
              { key: 'ready', header: 'Ready', render: (w) => <span className="font-mono tabular-nums">{w.ready}/{w.desired}</span> },
              {
                key: 'status',
                header: 'Health',
                render: (w) => (
                  <StatusBadge
                    variant={w.healthy ? 'healthy' : 'critical'}
                    label={w.healthy ? 'Healthy' : 'Degraded'}
                  />
                ),
              },
            ]}
          />
        )
      ) : pods.length === 0 ? (
        <EmptyState title="No pods" description="No pods match your current filter." />
      ) : (
        <VirtualTable<PodSummary>
          items={pods}
          rowKey={(p) => `${p.namespace}/${p.name}`}
          onRowClick={openPodDrawer}
          columns={[
            { key: 'ns', header: 'Namespace', render: (p) => <span className="font-mono">{p.namespace}</span> },
            { key: 'name', header: 'Pod', render: (p) => <span className="font-mono font-medium">{p.name}</span> },
            { key: 'node', header: 'Node', render: (p) => <span className="font-mono text-zinc-500">{p.nodeName ?? '-'}</span> },
            { key: 'phase', header: 'Phase', render: (p) => <span className="font-mono">{p.phase}</span> },
            { key: 'ready', header: 'Ready', render: (p) => <span className="font-mono tabular-nums">{p.ready}</span> },
            { key: 'cpu', header: 'CPU', render: (p) => <span className="font-mono tabular-nums text-zinc-500">{p.cpuUsage ?? '-'}</span> },
            { key: 'mem', header: 'Mem', render: (p) => <span className="font-mono tabular-nums text-zinc-500">{p.memoryUsage ?? '-'}</span> },
            {
              key: 'restarts',
              header: 'Restarts',
              render: (p) => (
                <span className={`font-mono tabular-nums ${p.restarts > 0 ? 'text-amber-600 dark:text-amber-400 font-medium' : ''}`}>
                  {p.restarts}
                </span>
              ),
            },
            {
              key: 'health',
              header: 'Status',
              render: (p) => (
                <StatusBadge
                  variant={p.issue ? 'critical' : 'healthy'}
                  label={p.issue ? 'Issue' : 'OK'}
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
