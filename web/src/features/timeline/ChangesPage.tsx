import { EmptyState } from '../../components/Skeleton'
import { StatusBadge } from '../../components/StatusBadge'
import type { MonitorSnapshot } from '../../types'

export function ChangesPage({ snapshot }: { snapshot: MonitorSnapshot }) {
  return (
    <div className="space-y-4">
      <div>
        <h1 className="text-base font-semibold tracking-tight">Changes &amp; Event Timeline</h1>
        <p className="text-xs text-zinc-500 dark:text-zinc-400">
          Chronological stream of cluster faults, Kubernetes Warning events, and log anomalies.
        </p>
      </div>

      {snapshot.timeline.length === 0 ? (
        <EmptyState
          title="No timeline events"
          description="No recent faults or warning events have been recorded."
        />
      ) : (
        <div className="rounded border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/60 divide-y divide-zinc-200 dark:divide-zinc-800">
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
      )}
    </div>
  )
}
