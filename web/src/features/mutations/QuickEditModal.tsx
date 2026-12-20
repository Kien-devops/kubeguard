import { useState } from 'react'
import { Check, Eye, X } from 'lucide-react'
import { quickPatchResource, type QuickPatchPayload } from '../../api/client'
import { useToast } from '../../components/ToastProvider'
import { DiffViewer } from './DiffViewer'

export function QuickEditModal({
  open,
  kind,
  namespace,
  name,
  onClose,
  onApplied,
}: {
  open: boolean
  kind: string
  namespace?: string
  name: string
  onClose: () => void
  onApplied?: () => void
}) {
  const { pushToast } = useToast()
  const isConfigMap = kind === 'ConfigMap'
  const [mode, setMode] = useState<'image' | 'resources' | 'configmap'>(
    isConfigMap ? 'configmap' : 'image',
  )
  const [container, setContainer] = useState('')
  const [image, setImage] = useState('')
  const [cpuReq, setCpuReq] = useState('100m')
  const [cpuLim, setCpuLim] = useState('500m')
  const [memReq, setMemReq] = useState('128Mi')
  const [memLim, setMemLim] = useState('512Mi')
  const [cmText, setCmText] = useState('KEY=value')
  const [diff, setDiff] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  if (!open) return null

  const buildPatch = (): QuickPatchPayload => {
    if (mode === 'image') {
      return { op: 'updateImage', container: container.trim(), image: image.trim() }
    }
    if (mode === 'resources') {
      return {
        op: 'updateResources',
        container: container.trim(),
        cpu_request: cpuReq.trim(),
        cpu_limit: cpuLim.trim(),
        memory_request: memReq.trim(),
        memory_limit: memLim.trim(),
      }
    }
    const data: Record<string, string> = {}
    for (const line of cmText.split('\n')) {
      const idx = line.indexOf('=')
      if (idx > 0) {
        data[line.slice(0, idx).trim()] = line.slice(idx + 1)
      }
    }
    return { op: 'updateConfigMap', data }
  }

  const run = async (dryRun: boolean) => {
    setBusy(true)
    setError(null)
    try {
      const res = await quickPatchResource({
        kind,
        namespace,
        name,
        patch: buildPatch(),
        dryRun,
      })
      setDiff(res.diff)
      if (!dryRun) {
        pushToast(`Patched ${kind}/${name}`, 'success')
        onApplied?.()
        onClose()
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Quick patch failed')
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-4">
      <div className="w-full max-w-2xl rounded-lg border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-950 shadow-xl">
        <div className="flex items-center justify-between px-4 py-3 border-b border-zinc-200 dark:border-zinc-800">
          <h2 className="text-sm font-semibold">
            Quick Edit · {kind}/{namespace ? `${namespace}/` : ''}{name}
          </h2>
          <button
            type="button"
            onClick={onClose}
            className="p-1 rounded-md text-zinc-500 hover:bg-zinc-100 dark:hover:bg-zinc-900"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="p-4 space-y-3">
          {!isConfigMap && (
            <div className="flex gap-1.5">
              <button
                type="button"
                onClick={() => { setMode('image'); setDiff(null) }}
                className={`px-2.5 py-1 rounded-md border text-xs font-mono ${
                  mode === 'image' ? 'border-sky-500 bg-sky-500/10 text-sky-700 dark:text-sky-300' : 'border-zinc-300 dark:border-zinc-700'
                }`}
              >
                Update Image
              </button>
              <button
                type="button"
                onClick={() => { setMode('resources'); setDiff(null) }}
                className={`px-2.5 py-1 rounded-md border text-xs font-mono ${
                  mode === 'resources' ? 'border-sky-500 bg-sky-500/10 text-sky-700 dark:text-sky-300' : 'border-zinc-300 dark:border-zinc-700'
                }`}
              >
                Requests / Limits
              </button>
            </div>
          )}

          {mode !== 'configmap' && (
            <div className="space-y-1">
              <label className="text-[11px] font-mono text-zinc-500">Container name</label>
              <input
                type="text"
                value={container}
                onChange={(e) => { setContainer(e.target.value); setDiff(null) }}
                placeholder="app"
                className="w-full px-2.5 py-1.5 rounded-md border border-zinc-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-xs font-mono"
              />
            </div>
          )}

          {mode === 'image' && (
            <div className="space-y-1">
              <label className="text-[11px] font-mono text-zinc-500">New image</label>
              <input
                type="text"
                value={image}
                onChange={(e) => { setImage(e.target.value); setDiff(null) }}
                placeholder="ghcr.io/org/app:v1.2.3"
                className="w-full px-2.5 py-1.5 rounded-md border border-zinc-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-xs font-mono"
              />
            </div>
          )}

          {mode === 'resources' && (
            <div className="grid grid-cols-2 gap-2.5">
              <div>
                <label className="text-[11px] font-mono text-zinc-500">CPU Request</label>
                <input value={cpuReq} onChange={(e) => { setCpuReq(e.target.value); setDiff(null) }} className="w-full px-2.5 py-1.5 rounded-md border border-zinc-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-xs font-mono" />
              </div>
              <div>
                <label className="text-[11px] font-mono text-zinc-500">CPU Limit</label>
                <input value={cpuLim} onChange={(e) => { setCpuLim(e.target.value); setDiff(null) }} className="w-full px-2.5 py-1.5 rounded-md border border-zinc-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-xs font-mono" />
              </div>
              <div>
                <label className="text-[11px] font-mono text-zinc-500">Memory Request</label>
                <input value={memReq} onChange={(e) => { setMemReq(e.target.value); setDiff(null) }} className="w-full px-2.5 py-1.5 rounded-md border border-zinc-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-xs font-mono" />
              </div>
              <div>
                <label className="text-[11px] font-mono text-zinc-500">Memory Limit</label>
                <input value={memLim} onChange={(e) => { setMemLim(e.target.value); setDiff(null) }} className="w-full px-2.5 py-1.5 rounded-md border border-zinc-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-xs font-mono" />
              </div>
            </div>
          )}

          {mode === 'configmap' && (
            <div className="space-y-1">
              <label className="text-[11px] font-mono text-zinc-500">Key=Value entries (one per line)</label>
              <textarea
                rows={6}
                value={cmText}
                onChange={(e) => { setCmText(e.target.value); setDiff(null) }}
                className="w-full p-2.5 rounded-md border border-zinc-300 dark:border-zinc-700 bg-zinc-950 text-zinc-100 text-xs font-mono"
              />
            </div>
          )}

          {error && (
            <div className="p-2.5 rounded-md border border-red-500/30 bg-red-500/5 text-xs font-mono text-red-600 dark:text-red-400">
              {error}
            </div>
          )}

          {diff !== null && <DiffViewer diff={diff} />}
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
            disabled={busy}
            onClick={() => run(true)}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md border border-sky-500/50 bg-sky-500/10 text-sky-700 dark:text-sky-300 text-xs font-mono"
          >
            <Eye className="w-3.5 h-3.5" />
            Preview Diff
          </button>
          <button
            type="button"
            disabled={busy || diff === null}
            onClick={() => run(false)}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md bg-emerald-600 text-white text-xs font-mono disabled:opacity-40"
          >
            <Check className="w-3.5 h-3.5" />
            Apply Patch
          </button>
        </div>
      </div>
    </div>
  )
}
