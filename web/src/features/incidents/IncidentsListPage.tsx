import { useMemo, useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { BellOff, BellRing } from 'lucide-react'
import { silenceIncident, unsilenceIncident } from '../../api/client'
import { EmptyState, ErrorBanner, LoadingSkeleton } from '../../components/Skeleton'
import { StatusBadge } from '../../components/StatusBadge'
import { useToast } from '../../components/ToastProvider'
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
  const { pushToast } = useToast()
  const [showSilenced, setShowSilenced] = useState(true)
  const [busyId, setBusyId] = useState<string | null>(null)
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

  const silencedCount = useMemo(
    () => incidents.filter((i) => i.silenced).length,
    [incidents],
  )

  const filtered = useMemo(() => {
    const q = values.q.trim().toLowerCase()
    return incidents.filter((inc) => {
      if (!showSilenced && inc.silenced) return false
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
  }, [incidents, values, showSilenced])

  const handleToggleSilence = async (
    e: React.MouseEvent,
    inc: IncidentRecord,
    durationSeconds?: number,
  ) => {
    e.stopPropagation()
    setBusyId(inc.id)
    try {
      if (inc.silenced) {
        await unsilenceIncident(inc.id)
        pushToast('Incident unsilenced', 'info')
      } else {
        await silenceIncident(inc.id, {
          durationSeconds,
          reason: 'Silenced from Incidents list',
        })
        pushToast(
          durationSeconds ? `Silenced for ${Math.round(durationSeconds / 3600)}h` : 'Silenced indefinitely',
          'success',
        )
      }
    } catch (err) {
      pushToast(err instanceof Error ? err.message : 'Action failed', 'error')
    } finally {
      setBusyId(null)
    }
  }

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-base font-semibold tracking-tight">Incidents &amp; Root Cause Analysis</h1>
          <p className="text-xs text-zinc-500 dark:text-zinc-400">
            Correlated findings grouped by causal dependency. Silence noisy incidents to exclude them from alerts and Health Score.
          </p>
        </div>
      </div>

      <div className="flex flex-wrap items-center gap-2">
        <input
          type="search"
          value={values.q}
          onChange={(e) => setFilter('q', e.target.value)}
          placeholder="Filter incidents..."
          className="px-2.5 py-1.5 rounded-md border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 text-xs font-mono w-56"
        />
        <select
          value={values.severity}
          onChange={(e) => setFilter('severity', e.target.value)}
          className="px-2.5 py-1.5 rounded-md border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 text-xs font-mono"
        >
          <option value="all">Severity: All</option>
          <option value="Critical">Critical</option>
          <option value="Warning">Warning</option>
        </select>
        <select
          value={values.namespace}
          onChange={(e) => setFilter('namespace', e.target.value)}
          className="px-2.5 py-1.5 rounded-md border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 text-xs font-mono"
        >
          {namespaces.map((ns) => (
            <option key={ns} value={ns}>
              {ns === 'all' ? 'Namespace: All' : ns}
            </option>
          ))}
        </select>
        <label className="inline-flex items-center gap-1.5 text-xs font-mono px-2.5 py-1.5 rounded-md border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 cursor-pointer select-none">
          <input
            type="checkbox"
            checked={showSilenced}
            onChange={(e) => setShowSilenced(e.target.checked)}
          />
          Show silenced ({silencedCount})
        </label>
        {(values.severity !== 'all' || values.namespace !== 'all' || values.q) && (
          <button
            type="button"
            onClick={resetFilters}
            className="px-2.5 py-1.5 rounded-md border border-zinc-200 dark:border-zinc-800 text-xs font-mono text-zinc-600 dark:text-zinc-300 hover:bg-zinc-100 dark:hover:bg-zinc-800"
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
              <div
                key={inc.id}
                role="button"
                tabIndex={0}
                onClick={() => navigate(`/incidents/${encodeURIComponent(inc.id)}`)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter' || e.key === ' ') {
                    e.preventDefault()
                    navigate(`/incidents/${encodeURIComponent(inc.id)}`)
                  }
                }}
                className={`w-full text-left rounded-lg border bg-white dark:bg-zinc-900/60 hover:border-sky-500/40 p-4 transition-colors space-y-2 cursor-pointer ${
                  inc.silenced
                    ? 'border-zinc-200/70 dark:border-zinc-800/70 opacity-65'
                    : 'border-zinc-200 dark:border-zinc-800'
                }`}
              >
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex flex-wrap items-center gap-2">
                    <StatusBadge
                      variant={inc.severity === 'Critical' ? 'critical' : 'warning'}
                      label={inc.severity}
                    />
                    <StatusBadge variant="neutral" label={inc.phase} />
                    {inc.silenced && (
                      <StatusBadge
                        variant="info"
                        label={
                          inc.silencedUntil
                            ? `Silenced until ${new Date(inc.silencedUntil).toLocaleTimeString()}`
                            : 'Silenced'
                        }
                      />
                    )}
                    <span className="text-xs font-mono text-zinc-500 dark:text-zinc-400">
                      {inc.namespace ?? 'cluster'}
                    </span>
                  </div>
                  <div className="flex items-center gap-2 text-[11px] font-mono text-zinc-500 dark:text-zinc-400 tabular-nums">
                    <span>{inc.confidence}%</span>
                    <span>· {inc.findingRefs.length} findings</span>
                    {inc.silenced ? (
                      <button
                        type="button"
                        disabled={busyId === inc.id}
                        onClick={(e) => handleToggleSilence(e, inc)}
                        className="inline-flex items-center gap-1 px-2 py-1 rounded-md border border-zinc-300 dark:border-zinc-700 hover:bg-zinc-100 dark:hover:bg-zinc-800 text-zinc-700 dark:text-zinc-200"
                      >
                        <BellRing className="w-3 h-3" /> Unmute
                      </button>
                    ) : (
                      <div className="inline-flex items-center gap-1">
                        <button
                          type="button"
                          disabled={busyId === inc.id}
                          onClick={(e) => handleToggleSilence(e, inc, 3600)}
                          className="inline-flex items-center gap-1 px-2 py-1 rounded-md border border-zinc-200 dark:border-zinc-800 hover:bg-zinc-100 dark:hover:bg-zinc-800"
                          title="Mute for 1 hour"
                        >
                          <BellOff className="w-3 h-3" /> 1h
                        </button>
                        <button
                          type="button"
                          disabled={busyId === inc.id}
                          onClick={(e) => handleToggleSilence(e, inc, 86400)}
                          className="px-2 py-1 rounded-md border border-zinc-200 dark:border-zinc-800 hover:bg-zinc-100 dark:hover:bg-zinc-800"
                          title="Mute for 24 hours"
                        >
                          24h
                        </button>
                        <button
                          type="button"
                          disabled={busyId === inc.id}
                          onClick={(e) => handleToggleSilence(e, inc, undefined)}
                          className="px-2 py-1 rounded-md border border-zinc-200 dark:border-zinc-800 hover:bg-zinc-100 dark:hover:bg-zinc-800"
                          title="Mute permanently until unsilenced"
                        >
                          Mute
                        </button>
                      </div>
                    )}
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
              </div>
            )
          })}
        </div>
      )}
    </div>
  )
}
