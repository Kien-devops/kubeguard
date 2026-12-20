import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { fetchMutationAudit } from '../../api/client'
import { EmptyState, LoadingSkeleton } from '../../components/Skeleton'
import { StatusBadge } from '../../components/StatusBadge'
import { DiffViewer } from '../mutations/DiffViewer'
import type { MonitorSnapshot } from '../../types'

export function ChangesPage({ snapshot }: { snapshot: MonitorSnapshot }) {
  const [tab, setTab] = useState<'timeline' | 'audit'>('timeline')
  const [expandedAuditId, setExpandedAuditId] = useState<string | null>(null)

  const auditQuery = useQuery({
    queryKey: ['mutation-audit'],
    queryFn: fetchMutationAudit,
    refetchInterval: 10_000,
    enabled: tab === 'audit',
  })

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-base font-semibold tracking-tight">Changes &amp; Mutation Audit</h1>
          <p className="text-xs text-zinc-500 dark:text-zinc-400">
            Chronological cluster faults, Kubernetes events, and operator mutation audit log.
          </p>
        </div>

        <div className="inline-flex rounded-md border border-zinc-200 dark:border-zinc-800 bg-zinc-50 dark:bg-zinc-900 p-0.5 text-xs font-mono">
          <button
            type="button"
            onClick={() => setTab('timeline')}
            className={`px-3 py-1 rounded ${
              tab === 'timeline'
                ? 'bg-white dark:bg-zinc-950 text-zinc-900 dark:text-zinc-100 shadow-sm'
                : 'text-zinc-500'
            }`}
          >
            Timeline ({snapshot.timeline.length})
          </button>
          <button
            type="button"
            onClick={() => setTab('audit')}
            className={`px-3 py-1 rounded ${
              tab === 'audit'
                ? 'bg-white dark:bg-zinc-950 text-zinc-900 dark:text-zinc-100 shadow-sm'
                : 'text-zinc-500'
            }`}
          >
            Mutation Audit
          </button>
        </div>
      </div>

      {tab === 'timeline' ? (
        snapshot.timeline.length === 0 ? (
          <EmptyState
            title="No timeline events"
            description="No recent faults or warning events have been recorded."
          />
        ) : (
          <div className="rounded-md border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/60 divide-y divide-zinc-200 dark:divide-zinc-800">
            {snapshot.timeline.map((ev, idx) => (
              <div key={idx} className="p-3.5 flex flex-wrap items-start justify-between gap-3 text-xs">
                <div className="space-y-1 min-w-0">
                  <div className="flex items-center gap-2">
                    <StatusBadge
                      variant={ev.severity === 'Critical' ? 'critical' : 'warning'}
                      label={ev.severity}
                    />
                    <span className="font-mono text-zinc-500">
                      {ev.source} · {ev.kind}/{ev.resource}
                    </span>
                    {ev.namespace && (
                      <span className="font-mono text-zinc-500">({ev.namespace})</span>
                    )}
                  </div>
                  <div className="font-medium text-zinc-900 dark:text-zinc-100">{ev.title}</div>
                  <div className="font-mono text-[11px] text-zinc-600 dark:text-zinc-400 break-words">
                    {ev.detail}
                  </div>
                </div>
                <div className="text-[11px] font-mono text-zinc-500 shrink-0">{ev.timestamp}</div>
              </div>
            ))}
          </div>
        )
      ) : auditQuery.isLoading ? (
        <LoadingSkeleton rows={4} />
      ) : !auditQuery.data || auditQuery.data.length === 0 ? (
        <EmptyState
          title="No mutation audit records"
          description="Create, edit, delete, exec, node drain, rollback, and hygiene actions will appear here."
        />
      ) : (
        <div className="rounded-md border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/60 divide-y divide-zinc-200 dark:divide-zinc-800">
          {auditQuery.data.map((entry) => {
            const expanded = expandedAuditId === entry.id
            return (
              <div key={entry.id} className="p-3.5 space-y-2 text-xs">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex flex-wrap items-center gap-2 font-mono">
                    <StatusBadge
                      variant={
                        entry.status === 'ok'
                          ? entry.dryRun
                            ? 'info'
                            : 'healthy'
                          : 'critical'
                      }
                      label={entry.action}
                    />
                    <span className="font-semibold">
                      {entry.kind}/{entry.namespace ? `${entry.namespace}/` : ''}
                      {entry.name}
                    </span>
                    {entry.dryRun && (
                      <span className="px-1.5 py-0.5 rounded bg-zinc-200 dark:bg-zinc-800 text-[10px]">
                        DRY-RUN
                      </span>
                    )}
                  </div>
                  <span className="text-[11px] font-mono text-zinc-500">
                    {new Date(entry.timestamp).toLocaleString()}
                  </span>
                </div>
                <div className="font-mono text-[11px] text-zinc-600 dark:text-zinc-300">
                  {entry.summary}
                </div>
                {entry.diffPreview && (
                  <div>
                    <button
                      type="button"
                      onClick={() => setExpandedAuditId(expanded ? null : entry.id)}
                      className="text-[11px] font-mono text-sky-600 dark:text-sky-400 hover:underline"
                    >
                      {expanded ? 'Hide diff' : 'Show diff preview'}
                    </button>
                    {expanded && (
                      <div className="mt-2">
                        <DiffViewer diff={entry.diffPreview} />
                      </div>
                    )}
                  </div>
                )}
              </div>
            )
          })}
        </div>
      )}
    </div>
  )
}
