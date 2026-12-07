import { useMemo, useState } from 'react'
import { Copy } from 'lucide-react'
import { EmptyState } from '../../components/Skeleton'
import { StatusBadge } from '../../components/StatusBadge'
import { useToast } from '../../components/ToastProvider'
import type { MonitorSnapshot } from '../../types'
import { copyTextSafely } from '../../utils/export'

export function HygienePage({ snapshot }: { snapshot: MonitorSnapshot }) {
  const { pushToast } = useToast()
  const [categoryFilter, setCategoryFilter] = useState('all')
  const [namespaceFilter, setNamespaceFilter] = useState('all')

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

        <div className="flex items-center gap-2">
          <select
            value={categoryFilter}
            onChange={(e) => setCategoryFilter(e.target.value)}
            className="px-2.5 py-1.5 rounded border border-zinc-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-xs font-mono"
          >
            <option value="all">Category: All</option>
            <option value="Orphaned">Orphaned</option>
            <option value="BestPractice">BestPractice</option>
            <option value="Security">Security</option>
          </select>

          <select
            value={namespaceFilter}
            onChange={(e) => setNamespaceFilter(e.target.value)}
            className="px-2.5 py-1.5 rounded border border-zinc-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-xs font-mono"
          >
            {namespaces.map((ns) => (
              <option key={ns} value={ns}>
                {ns === 'all' ? 'Namespace: All' : ns}
              </option>
            ))}
          </select>
        </div>
      </div>

      {filtered.length === 0 ? (
        <EmptyState
          title="No hygiene findings"
          description="No orphaned resources or best-practice violations matched your filters."
        />
      ) : (
        <div className="space-y-2">
          {filtered.map((item) => (
            <div
              key={item.id}
              className="rounded border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/60 p-3.5 flex flex-wrap items-start justify-between gap-3"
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

              {item.suggestedCommand && (
                <button
                  type="button"
                  onClick={() => handleCopy(item.suggestedCommand!)}
                  className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded border border-zinc-300 dark:border-zinc-700 text-xs font-mono hover:bg-zinc-100 dark:hover:bg-zinc-800 shrink-0"
                >
                  <Copy className="w-3.5 h-3.5" />
                  Copy Command
                </button>
              )}
            </div>
          ))}
        </div>
      )}
    </div>
  )
}
