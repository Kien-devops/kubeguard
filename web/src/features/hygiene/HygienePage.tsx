import { useMemo, useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Check, Copy, Eye, Trash2 } from 'lucide-react'
import { fetchPolicies, fixHygieneFinding, pruneHygieneResources } from '../../api/client'
import { EmptyState } from '../../components/Skeleton'
import { StatusBadge } from '../../components/StatusBadge'
import { useToast } from '../../components/ToastProvider'
import { DiffViewer } from '../mutations/DiffViewer'
import type { HygieneFixResponse, HygienePruneResponse, MonitorSnapshot } from '../../types'
import { copyTextSafely } from '../../utils/export'

export function HygienePage({ snapshot }: { snapshot: MonitorSnapshot }) {
  const { pushToast } = useToast()
  const [categoryFilter, setCategoryFilter] = useState('all')
  const [namespaceFilter, setNamespaceFilter] = useState('all')
  const [busyId, setBusyId] = useState<string | null>(null)
  const [fixPreview, setFixPreview] = useState<{ findingId: string; res: HygieneFixResponse } | null>(null)
  const [prunePreview, setPrunePreview] = useState<HygienePruneResponse | null>(null)

  const { data: policies } = useQuery({
    queryKey: ['policies'],
    queryFn: fetchPolicies,
    staleTime: 15_000,
  })
  const mutationsEnabled = Boolean(policies?.mutations?.effectiveEnabled)

  const namespaces = useMemo(() => {
    const set = new Set(snapshot.hygiene.map((h) => h.namespace ?? 'cluster'))
    return ['all', ...Array.from(set).sort()]
  }, [snapshot.hygiene])

  const filtered = useMemo(() => {
    return snapshot.hygiene.filter((h) => {
      if (categoryFilter !== 'all' && h.category !== categoryFilter) return false
      if (namespaceFilter !== 'all' && (h.namespace ?? 'cluster') !== namespaceFilter) return false
      return true
    })
  }, [snapshot.hygiene, categoryFilter, namespaceFilter])

  const handleCopy = async (cmd: string) => {
    const ok = await copyTextSafely(cmd)
    pushToast(ok ? 'Copied kubectl command' : 'Copy failed', ok ? 'success' : 'error')
  }

  const handleFix = async (findingId: string, dryRun: boolean) => {
    setBusyId(findingId)
    try {
      const res = await fixHygieneFinding({ findingId, dryRun })
      if (dryRun) {
        setFixPreview({ findingId, res })
      } else {
        pushToast(res.summary, 'success')
        setFixPreview(null)
      }
    } catch (err) {
      pushToast(err instanceof Error ? err.message : 'Fix failed', 'error')
    } finally {
      setBusyId(null)
    }
  }

  const handlePrune = async (target: 'evicted-pods' | 'completed-jobs', dryRun: boolean) => {
    setBusyId(target)
    try {
      const res = await pruneHygieneResources({
        target,
        namespace: namespaceFilter !== 'all' && namespaceFilter !== 'cluster' ? namespaceFilter : undefined,
        dryRun,
      })
      if (dryRun) {
        setPrunePreview(res)
      } else {
        pushToast(
          `Pruned ${res.deleted.length} ${target} (${res.errors.length} errors)`,
          res.errors.length > 0 ? 'error' : 'success',
        )
        setPrunePreview(null)
      }
    } catch (err) {
      pushToast(err instanceof Error ? err.message : 'Prune failed', 'error')
    } finally {
      setBusyId(null)
    }
  }

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-base font-semibold tracking-tight">
            Cluster Hygiene &amp; Orphaned Resources
          </h1>
          <p className="text-xs text-zinc-500 dark:text-zinc-400">
            Detects unused PVCs, Services, ConfigMaps, stale Jobs, missing resource limits, and :latest tags. Health Score: <span className="font-mono font-semibold">{snapshot.healthScore}/100</span>
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          {mutationsEnabled && (
            <>
              <button
                type="button"
                disabled={busyId === 'evicted-pods'}
                onClick={() => handlePrune('evicted-pods', true)}
                className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-md border border-amber-500/40 text-amber-700 dark:text-amber-300 hover:bg-amber-500/10 text-xs font-mono"
              >
                <Trash2 className="w-3 h-3" /> Prune Evicted Pods
              </button>
              <button
                type="button"
                disabled={busyId === 'completed-jobs'}
                onClick={() => handlePrune('completed-jobs', true)}
                className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-md border border-zinc-300 dark:border-zinc-700 hover:bg-zinc-100 dark:hover:bg-zinc-800 text-xs font-mono"
              >
                <Trash2 className="w-3 h-3" /> Prune Completed Jobs
              </button>
            </>
          )}

          <select
            value={categoryFilter}
            onChange={(e) => setCategoryFilter(e.target.value)}
            className="px-2.5 py-1.5 rounded-md border border-zinc-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-xs font-mono"
          >
            <option value="all">Category: All</option>
            <option value="Orphaned">Orphaned</option>
            <option value="BestPractice">BestPractice</option>
            <option value="Security">Security</option>
          </select>

          <select
            value={namespaceFilter}
            onChange={(e) => setNamespaceFilter(e.target.value)}
            className="px-2.5 py-1.5 rounded-md border border-zinc-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-xs font-mono"
          >
            {namespaces.map((ns) => (
              <option key={ns} value={ns}>
                {ns === 'all' ? 'Namespace: All' : ns}
              </option>
            ))}
          </select>
        </div>
      </div>

      {prunePreview && (
        <div className="rounded-md border border-amber-500/40 bg-amber-500/5 p-4 space-y-2 text-xs font-mono">
          <div className="font-semibold text-amber-700 dark:text-amber-300">
            Bulk Prune Preview: {prunePreview.target} ({prunePreview.matched.length} matched)
          </div>
          <div className="text-zinc-600 dark:text-zinc-300 break-all">
            {prunePreview.matched.length > 0 ? prunePreview.matched.join(', ') : 'No matching resources found.'}
          </div>
          <div className="flex items-center gap-2 pt-1">
            {prunePreview.matched.length > 0 && (
              <button
                type="button"
                disabled={busyId === prunePreview.target}
                onClick={() =>
                  handlePrune(
                    prunePreview.target === 'evicted-pods' ? 'evicted-pods' : 'completed-jobs',
                    false,
                  )
                }
                className="px-3 py-1 rounded-md bg-red-600 text-white text-xs font-mono"
              >
                Confirm Delete ({prunePreview.matched.length})
              </button>
            )}
            <button
              type="button"
              onClick={() => setPrunePreview(null)}
              className="px-3 py-1 rounded-md border border-zinc-300 dark:border-zinc-700 text-xs font-mono"
            >
              Cancel
            </button>
          </div>
        </div>
      )}

      {fixPreview && (
        <div className="rounded-md border border-sky-500/40 bg-sky-500/5 p-4 space-y-2 text-xs font-mono">
          <div className="font-semibold text-sky-700 dark:text-sky-300">
            Fix Preview: {fixPreview.res.summary}
          </div>
          <DiffViewer diff={fixPreview.res.diff} />
          <div className="flex items-center gap-2 pt-1">
            <button
              type="button"
              disabled={busyId === fixPreview.findingId}
              onClick={() => handleFix(fixPreview.findingId, false)}
              className="inline-flex items-center gap-1 px-3 py-1 rounded-md bg-emerald-600 text-white text-xs font-mono"
            >
              <Check className="w-3 h-3" /> Apply Fix
            </button>
            <button
              type="button"
              onClick={() => setFixPreview(null)}
              className="px-3 py-1 rounded-md border border-zinc-300 dark:border-zinc-700 text-xs font-mono"
            >
              Cancel
            </button>
          </div>
        </div>
      )}

      {filtered.length === 0 ? (
        <EmptyState
          title="No hygiene findings"
          description="No orphaned resources or best-practice violations matched your filters."
        />
      ) : (
        <div className="space-y-2">
          {filtered.map((item) => {
            const isFixable =
              (item.category === 'Orphaned' &&
                ['Job', 'ConfigMap', 'Service', 'PersistentVolumeClaim'].includes(item.resourceKind)) ||
              (item.category === 'BestPractice' &&
                item.issue.toLowerCase().includes('limits') &&
                ['Deployment', 'StatefulSet', 'DaemonSet'].includes(item.resourceKind))

            return (
              <div
                key={item.id}
                className="rounded-md border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/60 p-3.5 flex flex-wrap items-start justify-between gap-3"
              >
                <div className="space-y-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <StatusBadge
                      variant={item.severity === 'Critical' ? 'critical' : 'warning'}
                      label={item.category}
                    />
                    <span className="text-xs font-mono font-semibold">
                      {item.resourceKind}: {item.namespace ? `${item.namespace}/` : ''}
                      {item.resourceName}
                    </span>
                  </div>
                  <div className="text-xs text-zinc-700 dark:text-zinc-200">{item.issue}</div>
                  <div className="text-[11px] text-zinc-500 dark:text-zinc-400">
                    {item.recommendation}
                  </div>
                </div>

                <div className="flex items-center gap-2">
                  {mutationsEnabled && isFixable && (
                    <button
                      type="button"
                      disabled={busyId === item.id}
                      onClick={() => handleFix(item.id, true)}
                      className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-md border border-sky-500/40 bg-sky-500/10 text-sky-700 dark:text-sky-300 text-[11px] font-mono"
                    >
                      <Eye className="w-3 h-3" /> Preview Fix
                    </button>
                  )}
                  {item.suggestedCommand && (
                    <button
                      type="button"
                      onClick={() => handleCopy(item.suggestedCommand!)}
                      className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-md border border-zinc-300 dark:border-zinc-700 text-[11px] font-mono hover:bg-zinc-100 dark:hover:bg-zinc-800"
                    >
                      <Copy className="w-3 h-3" /> Copy command
                    </button>
                  )}
                </div>
              </div>
            )
          })}
        </div>
      )}
    </div>
  )
}
