import { useMemo, useState } from 'react'
import { Copy, Download } from 'lucide-react'
import { EmptyState, ErrorBanner, LoadingSkeleton } from '../../components/Skeleton'
import { StatusBadge } from '../../components/StatusBadge'
import { useToast } from '../../components/ToastProvider'
import { useUrlFilters } from '../../hooks/useUrlFilters'
import type { ErrorRecord } from '../../types'
import { copyTextSafely, errorsToMarkdown } from '../../utils/export'

interface FindingsPageProps {
  errors: ErrorRecord[]
  loading: boolean
  error: Error | null
  onRetry: () => void
}

export function FindingsPage({ errors, loading, error, onRetry }: FindingsPageProps) {
  const { pushToast } = useToast()
  const { values, setFilter, resetFilters } = useUrlFilters({
    severity: 'all',
    component: 'all',
    namespace: 'all',
    q: '',
  })
  const [expandedId, setExpandedId] = useState<string | null>(null)

  const namespaces = useMemo(() => {
    const set = new Set<string>()
    for (const e of errors) set.add(e.namespace ?? 'cluster')
    return ['all', ...Array.from(set).sort()]
  }, [errors])

  const filtered = useMemo(() => {
    const q = values.q.trim().toLowerCase()
    return errors.filter((e) => {
      if (values.severity !== 'all' && e.severity !== values.severity) return false
      if (values.component !== 'all' && e.component !== values.component) return false
      if (values.namespace !== 'all' && (e.namespace ?? 'cluster') !== values.namespace) {
        return false
      }
      if (q) {
        const hay = `${e.resourceKind} ${e.resourceName} ${e.symptom} ${e.namespace ?? ''}`.toLowerCase()
        if (!hay.includes(q)) return false
      }
      return true
    })
  }, [errors, values])

  const handleCopyMd = async () => {
    const ok = await copyTextSafely(errorsToMarkdown(filtered))
    pushToast(ok ? 'Copied Markdown report' : 'Copy failed', ok ? 'success' : 'error')
  }

  const exportUrl = (format: 'md' | 'json') => {
    const p = new URLSearchParams({ format })
    if (values.namespace !== 'all') p.set('namespace', values.namespace)
    if (values.severity !== 'all') p.set('severity', values.severity)
    if (values.component !== 'all') p.set('component', values.component)
    if (values.q.trim()) p.set('search', values.q.trim())
    return `/api/errors/export?${p.toString()}`
  }

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-base font-semibold tracking-tight">System Findings</h1>
          <p className="text-xs text-zinc-500 dark:text-zinc-400">
            Deduplicated findings backed by <code className="font-mono">SystemError</code> CRs.
          </p>
        </div>

        <div className="flex items-center gap-2 font-mono text-xs">
          <button
            type="button"
            onClick={handleCopyMd}
            className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded border border-zinc-300 dark:border-zinc-700 hover:bg-zinc-100 dark:hover:bg-zinc-800"
          >
            <Copy className="w-3.5 h-3.5" /> Copy MD
          </button>
          <a
            href={exportUrl('md')}
            className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded border border-zinc-300 dark:border-zinc-700 hover:bg-zinc-100 dark:hover:bg-zinc-800"
          >
            <Download className="w-3.5 h-3.5" /> .md
          </a>
          <a
            href={exportUrl('json')}
            className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded border border-zinc-300 dark:border-zinc-700 hover:bg-zinc-100 dark:hover:bg-zinc-800"
          >
            <Download className="w-3.5 h-3.5" /> .json
          </a>
        </div>
      </div>

      <div className="flex flex-wrap items-center gap-2">
        <input
          type="search"
          value={values.q}
          onChange={(e) => setFilter('q', e.target.value)}
          placeholder="Search resource or symptom..."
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
          value={values.component}
          onChange={(e) => setFilter('component', e.target.value)}
          className="px-2.5 py-1.5 rounded border border-zinc-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-xs font-mono"
        >
          <option value="all">Component: All</option>
          <option value="ControlPlane">ControlPlane</option>
          <option value="Node">Node</option>
          <option value="Workload">Workload</option>
          <option value="Pod">Pod</option>
          <option value="Network">Network</option>
          <option value="Storage">Storage</option>
          <option value="Logs">Logs</option>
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
        {(values.severity !== 'all' ||
          values.component !== 'all' ||
          values.namespace !== 'all' ||
          values.q) && (
          <button
            type="button"
            onClick={resetFilters}
            className="px-2.5 py-1.5 rounded border border-zinc-300 dark:border-zinc-700 text-xs font-mono text-zinc-600 dark:text-zinc-300"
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
          title="No findings match filters"
          description="All monitored resources in this view are healthy."
        />
      ) : (
        <div className="space-y-2">
          {filtered.map((err) => {
            const expanded = expandedId === err.id
            return (
              <div
                key={err.id}
                className="rounded border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/60"
              >
                <button
                  type="button"
                  onClick={() => setExpandedId(expanded ? null : err.id)}
                  className="w-full text-left px-4 py-3 flex flex-wrap items-center justify-between gap-2 hover:bg-zinc-50 dark:hover:bg-zinc-800/40"
                >
                  <div className="flex items-center gap-2 min-w-0">
                    <StatusBadge
                      variant={err.severity === 'Critical' ? 'critical' : 'warning'}
                      label={err.severity}
                    />
                    <StatusBadge variant="neutral" label={err.component} />
                    <span className="text-xs font-mono font-medium truncate">
                      {err.resourceKind}/{err.resourceName}
                    </span>
                    <span className="text-xs font-mono text-zinc-500">
                      ({err.namespace ?? 'cluster'})
                    </span>
                  </div>
                  <div className="text-[11px] font-mono text-zinc-500">
                    x{err.occurrences ?? 1} · {err.status ?? 'Active'}
                  </div>
                </button>
                <div className="px-4 pb-3 text-xs text-zinc-700 dark:text-zinc-300">
                  {err.symptom}
                </div>

                {expanded && (
                  <div className="px-4 pb-4 pt-2 border-t border-zinc-200 dark:border-zinc-800 space-y-3 text-xs">
                    {err.fingerprint && (
                      <div className="font-mono text-[11px] text-zinc-500">
                        Fingerprint: {err.fingerprint} · First seen: {err.firstSeen ?? err.timestamp}
                      </div>
                    )}
                    {err.events.length > 0 && (
                      <div className="space-y-1">
                        <div className="font-mono text-[11px] text-zinc-500">Events:</div>
                        {err.events.map((ev, i) => (
                          <div key={i} className="font-mono text-[11px]">
                            [{ev.reason}] {ev.message}
                          </div>
                        ))}
                      </div>
                    )}
                    {err.logSnippet && (
                      <pre className="p-2.5 rounded bg-zinc-950 text-zinc-200 text-[11px] font-mono overflow-x-auto max-h-52">
                        {err.logSnippet}
                      </pre>
                    )}
                    {err.suggestedCommands.length > 0 && (
                      <div className="flex flex-wrap gap-1.5">
                        {err.suggestedCommands.map((cmd, idx) => (
                          <button
                            key={idx}
                            type="button"
                            onClick={async () => {
                              const ok = await copyTextSafely(cmd)
                              pushToast(ok ? 'Command copied' : 'Copy failed', ok ? 'success' : 'error')
                            }}
                            className="px-2 py-1 rounded bg-zinc-100 dark:bg-zinc-950 border border-zinc-200 dark:border-zinc-800 font-mono text-[11px] hover:border-sky-500/40"
                          >
                            $ {cmd}
                          </button>
                        ))}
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
