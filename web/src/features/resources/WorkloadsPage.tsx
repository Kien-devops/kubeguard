import { useState } from 'react'
import { EmptyState } from '../../components/Skeleton'
import { StatusBadge } from '../../components/StatusBadge'
import { VirtualTable } from '../../components/VirtualTable'
import type { MonitorSnapshot, PodSummary, WorkloadSummary } from '../../types'

export function WorkloadsPage({ snapshot }: { snapshot: MonitorSnapshot }) {
  const [tab, setTab] = useState<'workloads' | 'pods'>('workloads')
  const [search, setSearch] = useState('')
  const q = search.trim().toLowerCase()

  const workloads = snapshot.workloads.filter((w) =>
    !q ? true : `${w.kind} ${w.namespace} ${w.name}`.toLowerCase().includes(q),
  )
  const pods = snapshot.pods.filter((p) =>
    !q ? true : `${p.namespace} ${p.name} ${p.phase}`.toLowerCase().includes(q),
  )

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-base font-semibold tracking-tight">Workloads &amp; Pods</h1>
          <p className="text-xs text-zinc-500 dark:text-zinc-400">
            Deployments, StatefulSets, DaemonSets, Jobs, and Pod container states.
          </p>
        </div>
        <div className="flex items-center gap-2">
          <input
            type="search"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            placeholder="Filter by name or namespace..."
            className="px-2.5 py-1.5 rounded border border-zinc-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-xs w-56"
          />
          <button
            type="button"
            onClick={() => setTab('workloads')}
            className={`px-2.5 py-1.5 rounded border text-xs font-mono ${
              tab === 'workloads'
                ? 'border-sky-500/40 bg-sky-500/10 text-sky-700 dark:text-sky-300'
                : 'border-zinc-300 dark:border-zinc-700'
            }`}
          >
            Workloads ({workloads.length})
          </button>
          <button
            type="button"
            onClick={() => setTab('pods')}
            className={`px-2.5 py-1.5 rounded border text-xs font-mono ${
              tab === 'pods'
                ? 'border-sky-500/40 bg-sky-500/10 text-sky-700 dark:text-sky-300'
                : 'border-zinc-300 dark:border-zinc-700'
            }`}
          >
            Pods ({pods.length})
          </button>
        </div>
      </div>

      {tab === 'workloads' ? (
        workloads.length === 0 ? (
          <EmptyState title="No workloads" description="No workloads match your filter." />
        ) : (
          <VirtualTable<WorkloadSummary>
            items={workloads}
            rowKey={(w) => `${w.kind}:${w.namespace}/${w.name}`}
            columns={[
              { key: 'kind', header: 'Kind', render: (w) => <span className="font-mono">{w.kind}</span> },
              { key: 'ns', header: 'Namespace', render: (w) => <span className="font-mono">{w.namespace}</span> },
              { key: 'name', header: 'Name', render: (w) => <span className="font-mono font-medium">{w.name}</span> },
              { key: 'ready', header: 'Ready', render: (w) => <span className="font-mono">{w.ready}/{w.desired}</span> },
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
        <EmptyState title="No pods" description="No pods match your filter." />
      ) : (
        <VirtualTable<PodSummary>
          items={pods}
          rowKey={(p) => `${p.namespace}/${p.name}`}
          columns={[
            { key: 'ns', header: 'Namespace', render: (p) => <span className="font-mono">{p.namespace}</span> },
            { key: 'name', header: 'Pod', render: (p) => <span className="font-mono font-medium">{p.name}</span> },
            { key: 'phase', header: 'Phase', render: (p) => <span className="font-mono">{p.phase}</span> },
            { key: 'ready', header: 'Ready', render: (p) => <span className="font-mono">{p.ready}</span> },
            { key: 'restarts', header: 'Restarts', render: (p) => <span className="font-mono">{p.restarts}</span> },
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
    </div>
  )
}
