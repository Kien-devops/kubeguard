import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { AlertTriangle, Trash2, X } from 'lucide-react'
import { deleteClusterResource, fetchBlastRadius } from '../../api/client'
import { useToast } from '../../components/ToastProvider'

export function DeleteResourceModal({
  open,
  kind,
  namespace,
  name,
  onClose,
  onDeleted,
}: {
  open: boolean
  kind: string
  namespace?: string
  name: string
  onClose: () => void
  onDeleted?: () => void
}) {
  const { pushToast } = useToast()
  const [confirmName, setConfirmName] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const { data: blast, isLoading } = useQuery({
    queryKey: ['blast-radius', kind, namespace ?? '', name],
    queryFn: () => fetchBlastRadius({ kind, namespace, name }),
    enabled: open,
    staleTime: 5_000,
  })

  if (!open) return null

  const canDelete = confirmName.trim() === name && !busy

  const handleDelete = async () => {
    setBusy(true)
    setError(null)
    try {
      const res = await deleteClusterResource({ kind, namespace, name, confirmName: confirmName.trim() })
      pushToast(res.message, 'success')
      setConfirmName('')
      onDeleted?.()
      onClose()
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Delete failed')
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-4">
      <div className="w-full max-w-lg rounded-lg border border-red-500/30 bg-white dark:bg-zinc-950 shadow-xl">
        <div className="flex items-center justify-between px-4 py-3 border-b border-zinc-200 dark:border-zinc-800">
          <div className="flex items-center gap-2 text-red-600 dark:text-red-400">
            <AlertTriangle className="w-4 h-4" />
            <h2 className="text-sm font-semibold">Delete {kind}</h2>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="p-1 rounded-md text-zinc-500 hover:bg-zinc-100 dark:hover:bg-zinc-900"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="p-4 space-y-3">
          <div className="text-xs font-mono text-zinc-700 dark:text-zinc-200">
            Target: <span className="font-semibold">{kind}/{namespace ? `${namespace}/` : ''}{name}</span>
          </div>

          {isLoading ? (
            <div className="text-xs font-mono text-zinc-500">Checking topology blast radius...</div>
          ) : blast && (blast.warnings.length > 0 || blast.impacted.length > 0) ? (
            <div className="p-3 rounded-md border border-amber-500/30 bg-amber-500/5 space-y-2">
              <div className="text-[11px] font-mono font-semibold text-amber-700 dark:text-amber-300">
                Blast Radius Impact ({blast.impacted.length} connected resource{blast.impacted.length === 1 ? '' : 's'})
              </div>
              {blast.warnings.map((w) => (
                <div key={w} className="text-[11px] font-mono text-amber-700 dark:text-amber-300">
                  • {w}
                </div>
              ))}
              <div className="max-h-28 overflow-y-auto space-y-1 pt-1">
                {blast.impacted.map((item) => (
                  <div key={item.id} className="text-[10px] font-mono text-zinc-600 dark:text-zinc-400">
                    [{item.direction} · d{item.depth}] {item.kind}/{item.namespace ? `${item.namespace}/` : ''}{item.name} ({item.relation})
                  </div>
                ))}
              </div>
            </div>
          ) : (
            <div className="text-[11px] font-mono text-zinc-500">
              No connected resources detected in current topology graph.
            </div>
          )}

          <div className="space-y-1.5">
            <label className="block text-[11px] font-mono text-zinc-500">
              Type <span className="font-semibold text-zinc-800 dark:text-zinc-200">{name}</span> to confirm permanent deletion:
            </label>
            <input
              type="text"
              value={confirmName}
              onChange={(e) => setConfirmName(e.target.value)}
              placeholder={name}
              className="w-full px-2.5 py-1.5 rounded-md border border-zinc-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-xs font-mono focus:outline-none focus:ring-1 focus:ring-red-500"
            />
          </div>

          {error && (
            <div className="p-2.5 rounded-md border border-red-500/30 bg-red-500/5 text-xs font-mono text-red-600 dark:text-red-400">
              {error}
            </div>
          )}
        </div>

        <div className="flex items-center justify-end gap-2 px-4 py-3 border-t border-zinc-200 dark:border-zinc-800">
          <button
            type="button"
            onClick={onClose}
            className="px-3 py-1.5 rounded-md border border-zinc-300 dark:border-zinc-700 text-xs font-mono"
          >
            Cancel
          </button>
          <button
            type="button"
            disabled={!canDelete}
            onClick={handleDelete}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md bg-red-600 text-white text-xs font-mono hover:bg-red-500 disabled:opacity-40"
          >
            <Trash2 className="w-3.5 h-3.5" />
            {busy ? 'Deleting...' : 'Confirm Delete'}
          </button>
        </div>
      </div>
    </div>
  )
}
