import { Link } from 'react-router-dom'
import { ErrorBanner, LoadingSkeleton } from '../../components/Skeleton'
import { StatusBadge } from '../../components/StatusBadge'
import type { MonitorSnapshot } from '../../types'

interface OverviewPageProps {
  snapshot: MonitorSnapshot
  loading: boolean
  error: Error | null
  onRetry: () => void
}

export function OverviewPage({ snapshot, loading, error, onRetry }: OverviewPageProps) {
  const { status, incidents, errors } = snapshot

  const cards = [
    {
      label: 'Health Score',
      value: `${snapshot.healthScore}/100`,
      sub: `${snapshot.hygiene.length} hygiene findings`,
      to: '/hygiene',
      healthy: snapshot.healthScore >= 80,
    },
    {
      label: 'Active Incidents',
      value: incidents.length,
      sub: `${errors.filter((e) => e.severity === 'Critical').length} critical findings`,
      to: '/incidents',
      healthy: incidents.length === 0,
    },
    {
      label: 'Nodes',
      value: `${status.nodes.healthy}/${status.nodes.healthy + status.nodes.unhealthy}`,
      sub: `${status.nodes.unhealthy} unhealthy`,
      to: '/nodes',
      healthy: status.nodes.unhealthy === 0,
    },
    {
      label: 'Pods',
      value: `${status.pods.healthy}/${status.pods.healthy + status.pods.unhealthy}`,
      sub: `${status.pods.unhealthy} unhealthy`,
      to: '/workloads',
      healthy: status.pods.unhealthy === 0,
    },
    {
      label: 'Services',
      value: `${status.services.healthy}/${status.services.healthy + status.services.unhealthy}`,
      sub: `${status.services.unhealthy} zero-endpoint`,
      to: '/network',
      healthy: status.services.unhealthy === 0,
    },
    {
      label: 'PVCs',
      value: `${status.pvcs.healthy}/${status.pvcs.healthy + status.pvcs.unhealthy}`,
      sub: `${status.pvcs.unhealthy} unbound`,
      to: '/storage',
      healthy: status.pvcs.unhealthy === 0,
    },
  ]

  return (
    <div className="space-y-5">
      <div>
        <h1 className="text-base font-semibold tracking-tight">Cluster Health Overview</h1>
        <p className="text-xs text-zinc-500 dark:text-zinc-400">
          Real-time Kubernetes health summary, active incidents, and collection status.
        </p>
      </div>

      {error && <ErrorBanner message={error.message} onRetry={onRetry} />}

      {loading ? (
        <LoadingSkeleton rows={4} />
      ) : (
        <>
          <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-6 gap-3">
            {cards.map((c) => (
              <Link
                key={c.label}
                to={c.to}
                className="rounded border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/60 hover:border-sky-500/40 p-3.5 space-y-1.5 transition-colors"
              >
                <div className="flex items-center justify-between">
                  <span className="text-[11px] font-mono uppercase text-zinc-500">{c.label}</span>
                  <StatusBadge
                    variant={c.healthy ? 'healthy' : 'critical'}
                    label={c.healthy ? 'OK' : 'ISSUE'}
                  />
                </div>
                <div className="text-xl font-semibold font-mono">{c.value}</div>
                <div className="text-[11px] text-zinc-500 dark:text-zinc-400">{c.sub}</div>
              </Link>
            ))}
          </div>

          <div className="grid grid-cols-1 lg:grid-cols-2 gap-4">
            <div className="rounded border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/60 p-4 space-y-3">
              <div className="flex items-center justify-between">
                <h2 className="text-xs font-mono uppercase tracking-wider text-zinc-500">
                  Top Active Incidents ({incidents.length})
                </h2>
                <Link to="/incidents" className="text-xs font-mono text-sky-600 dark:text-sky-400 hover:underline">
                  View all
                </Link>
              </div>
              {incidents.length === 0 ? (
                <p className="text-xs text-zinc-500">No active incidents detected.</p>
              ) : (
                <div className="space-y-2">
                  {incidents.slice(0, 5).map((inc) => (
                    <Link
                      key={inc.id}
                      to={`/incidents/${encodeURIComponent(inc.id)}`}
                      className="block rounded border border-zinc-200 dark:border-zinc-800 p-2.5 hover:border-sky-500/40 space-y-1"
                    >
                      <div className="flex items-center justify-between gap-2">
                        <StatusBadge
                          variant={inc.severity === 'Critical' ? 'critical' : 'warning'}
                          label={inc.severity}
                        />
                        <span className="text-[11px] font-mono text-zinc-500">
                          {inc.confidence}% confidence
                        </span>
                      </div>
                      <div className="text-xs font-medium truncate">{inc.title}</div>
                    </Link>
                  ))}
                </div>
              )}
            </div>

            <div className="rounded border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/60 p-4 space-y-3">
              <h2 className="text-xs font-mono uppercase tracking-wider text-zinc-500">
                Collector Health &amp; Metrics
              </h2>
              <div className="text-xs font-mono text-zinc-500">
                Metrics Server:{' '}
                <span className="text-zinc-800 dark:text-zinc-200">
                  {snapshot.metricsAvailable ? 'available' : 'unavailable'}
                </span>
              </div>
              <div className="grid grid-cols-2 sm:grid-cols-3 gap-2">
                {snapshot.collectionHealth.map((ch) => (
                  <div
                    key={ch.kind}
                    className="px-2.5 py-1.5 rounded border border-zinc-200 dark:border-zinc-800 flex items-center justify-between text-[11px] font-mono"
                  >
                    <span className="truncate">{ch.kind}</span>
                    <span className={ch.ok ? 'text-emerald-600 dark:text-emerald-400' : 'text-red-500'}>
                      {ch.ok ? ch.count : 'ERR'}
                    </span>
                  </div>
                ))}
              </div>
            </div>
          </div>
        </>
      )}
    </div>
  )
}
