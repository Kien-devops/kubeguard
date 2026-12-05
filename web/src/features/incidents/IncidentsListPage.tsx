import { useMemo } from 'react'
import { useNavigate } from 'react-router-dom'
import { EmptyState, ErrorBanner, LoadingSkeleton } from '../../components/Skeleton'
import { StatusBadge } from '../../components/StatusBadge'
import { useUrlFilters } from '../../hooks/useUrlFilters'
import type { IncidentRecord } from '../../types'

interface IncidentsListPageProps {
  incidents: IncidentRecord[]
  loading: boolean
  error: Error | null
  onRetry: () => void
}

export function IncidentsListPage({
  incidents,
  loading,
  error,
  onRetry,
}: IncidentsListPageProps) {
  const navigate = useNavigate()
  const { values, setFilter, resetFilters } = useUrlFilters({
    severity: 'all',
    namespace: 'all',
    q: '',
  })

  const namespaces = useMemo(() => {
    const set = new Set<string>()
    for (const inc of incidents) {
      set.add(inc.namespace ?? 'cluster')
    }
    return ['all', ...Array.from(set).sort()]
  }, [incidents])

  const filtered = useMemo(() => {
    const q = values.q.trim().toLowerCase()
    return incidents.filter((inc) => {
      if (values.severity !== 'all' && inc.severity !== values.severity) return false
      if (values.namespace !== 'all' && (inc.namespace ?? 'cluster') !== values.namespace) {
        return false
      }
      if (q) {
        const hay = `${inc.title} ${inc.id} ${inc.namespace ?? ''} ${inc.rootCauseCandidates.map((c) => c.summary).join(' ')}`.toLowerCase()
        if (!hay.includes(q)) return false
      }
      return true
    })
  }, [incidents, values])

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-base font-semibold tracking-tight">Incidents &amp; Root Cause Analysis</h1>
          <p className="text-xs text-zinc-500 dark:text-zinc-400">
            Correlated findings grouped by causal dependency with deterministic RCA confidence.
          </p>
        </div>
      </div>

      <div className="flex flex-wrap items-center gap-2">
        <input
          type="search"
          value={values.q}
          onChange={(e) => setFilter('q', e.target.value)}
          placeholder="Filter incidents..."
          className="px-2.5 py-1.5 rounded border border-zinc-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-xs w-56"
        />
        <select
          value={values.severity}
          onChange={(e) => setFilter('severity', e.target.value)}
          className="px-2.5 py-1.5 rounded border border-zinc-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-xs font-mono"
        >
          <option value="all">Severity: All</option>
          <option value="Critical">Critical</option>
          <option value="Warning">Warning</option>
        </select>
        <select
          value={values.namespace}
          onChange={(e) => setFilter('namespace', e.target.value)}
          className="px-2.5 py-1.5 rounded border border-zinc-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-xs font-mono"
        >
          {namespaces.map((ns) => (
            <option key={ns} value={ns}>
              {ns === 'all' ? 'Namespace: All' : ns}
            </option>
          ))}
        </select>
        {(values.severity !== 'all' || values.namespace !== 'all' || values.q) && (
          <button
            type="button"
            onClick={resetFilters}
            className="px-2.5 py-1.5 rounded border border-zinc-300 dark:border-zinc-700 text-xs font-mono text-zinc-600 dark:text-zinc-300 hover:bg-zinc-100 dark:hover:bg-zinc-800"
          >
            Reset
          </button>
        )}
      </div>

      {error && <ErrorBanner message={error.message} onRetry={onRetry} />}

      {loading ? (
        <LoadingSkeleton rows={5} />
      ) : filtered.length === 0 ? (
        <EmptyState
          title="No active incidents"
          description="No correlated incidents match your current filters. Cluster workloads and dependencies appear healthy."
        />
      ) : (
        <div className="space-y-2.5">
          {filtered.map((inc) => {
            const topCandidate = inc.rootCauseCandidates[0]
            return (
              <button
                key={inc.id}
                type="button"
                onClick={() => navigate(`/incidents/${encodeURIComponent(inc.id)}`)}
                className="w-full text-left rounded border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/60 hover:border-sky-500/40 p-4 transition-colors space-y-2"
              >
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex items-center gap-2">
                    <StatusBadge
                      variant={inc.severity === 'Critical' ? 'critical' : 'warning'}
                      label={inc.severity}
                    />
                    <StatusBadge variant="neutral" label={inc.phase} />
                    <span className="text-xs font-mono text-zinc-500 dark:text-zinc-400">
                      {inc.namespace ?? 'cluster'}
                    </span>
                  </div>
                  <div className="flex items-center gap-3 text-[11px] font-mono text-zinc-500 dark:text-zinc-400">
                    <span>Confidence: {inc.confidence}%</span>
                    <span>Findings: {inc.findingRefs.length}</span>
                    <span>Evidence: {inc.evidenceCount}</span>
                  </div>
                </div>

                <div className="text-sm font-medium text-zinc-900 dark:text-zinc-100">
                  {inc.title}
                </div>

                {topCandidate && (
                  <p className="text-xs text-zinc-600 dark:text-zinc-400 line-clamp-2">
                    <span className="font-mono text-sky-700 dark:text-sky-400">
                      [{topCandidate.ruleId}]
                    </span>{' '}
                    {topCandidate.explanation}
                  </p>
                )}
              </button>
            )
          })}
        </div>
      )}
    </div>
  )
}
