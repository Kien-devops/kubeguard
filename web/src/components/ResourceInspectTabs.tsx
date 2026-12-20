import { useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Check, Copy, Edit3, Eye, History, Minus, Plus, RotateCcw, ShieldOff } from 'lucide-react'
import {
  fetchDeploymentRevisions,
  fetchPolicies,
  fetchResourceEvents,
  fetchResourceYaml,
  replaceResourceYaml,
  requestRemediation,
  rollbackDeployment,
} from '../api/client'
import { DiffViewer } from '../features/mutations/DiffViewer'
import { useToast } from './ToastProvider'
import { copyTextSafely } from '../utils/export'

export function ResourceEventsTab({
  kind,
  namespace,
  name,
}: {
  kind: string
  namespace?: string
  name: string
}) {
  const { data, isLoading, error } = useQuery({
    queryKey: ['resource-events', kind, namespace ?? '', name],
    queryFn: () => fetchResourceEvents({ kind, namespace, name }),
    staleTime: 10_000,
    retry: 0,
  })

  if (isLoading) {
    return <div className="text-xs font-mono text-zinc-500 py-4">Loading Kubernetes events...</div>
  }
  if (error) {
    return (
      <div className="p-3 rounded-md border border-red-500/30 bg-red-500/5 text-xs font-mono text-red-600 dark:text-red-400">
        {error instanceof Error ? error.message : 'Failed to load events'}
      </div>
    )
  }
  if (!data || data.length === 0) {
    return (
      <div className="text-xs font-mono text-zinc-500 py-4">
        No recent Kubernetes events for {kind}/{name}.
      </div>
    )
  }

  return (
    <div className="space-y-2">
      {data.map((ev, idx) => {
        const isWarn = (ev.eventType ?? '').toLowerCase() === 'warning'
        return (
          <div
            key={`${ev.reason}-${idx}`}
            className={`p-2.5 rounded-md border text-[11px] font-mono space-y-1 ${
              isWarn
                ? 'border-amber-500/30 bg-amber-500/5'
                : 'border-zinc-200 dark:border-zinc-800 bg-zinc-50/50 dark:bg-zinc-900/40'
            }`}
          >
            <div className="flex items-center justify-between gap-2">
              <span
                className={`font-semibold ${
                  isWarn ? 'text-amber-700 dark:text-amber-300' : 'text-zinc-800 dark:text-zinc-200'
                }`}
              >
                {ev.reason}
              </span>
              <span className="text-[10px] text-zinc-500 tabular-nums">
                {ev.count ? `×${ev.count}` : ''} {ev.lastSeen ? new Date(ev.lastSeen).toLocaleTimeString() : ''}
              </span>
            </div>
            <div className="text-zinc-600 dark:text-zinc-300 break-words leading-relaxed">
              {ev.message}
            </div>
          </div>
        )
      })}
    </div>
  )
}

export function ResourceYamlTab({
  kind,
  namespace,
  name,
}: {
  kind: string
  namespace?: string
  name: string
}) {
  const { pushToast } = useToast()
  const queryClient = useQueryClient()
  const isSecret = kind.toLowerCase() === 'secret'
  const [editing, setEditing] = useState(false)
  const [draft, setDraft] = useState('')
  const [diff, setDiff] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const [editError, setEditError] = useState<string | null>(null)

  const { data: policies } = useQuery({
    queryKey: ['policies'],
    queryFn: fetchPolicies,
    staleTime: 15_000,
  })
  const canEdit = Boolean(policies?.mutations?.effectiveEnabled) && !isSecret

  const { data, isLoading, error } = useQuery({
    queryKey: ['resource-yaml', kind, namespace ?? '', name],
    queryFn: () => fetchResourceYaml({ kind, namespace, name }),
    enabled: !isSecret,
    staleTime: 15_000,
    retry: 0,
  })

  if (isSecret) {
    return (
      <div className="p-3 rounded-md border border-zinc-200 dark:border-zinc-800 bg-zinc-50 dark:bg-zinc-900/60 text-xs font-mono text-zinc-500 flex items-start gap-2">
        <ShieldOff className="w-4 h-4 shrink-0 mt-0.5 text-zinc-400" />
        <span>
          Zero-Trust policy: KubeGuard never reads or displays Kubernetes Secret contents.
        </span>
      </div>
    )
  }

  if (isLoading) {
    return <div className="text-xs font-mono text-zinc-500 py-4">Fetching live YAML manifest...</div>
  }
  if (error) {
    return (
      <div className="p-3 rounded-md border border-red-500/30 bg-red-500/5 text-xs font-mono text-red-600 dark:text-red-400">
        {error instanceof Error ? error.message : 'Failed to fetch YAML'}
      </div>
    )
  }

  const handleCopy = async () => {
    if (!data?.yaml) return
    const ok = await copyTextSafely(data.yaml)
    pushToast(ok ? 'Copied YAML to clipboard' : 'Copy failed', ok ? 'success' : 'error')
  }

  const startEdit = () => {
    setDraft(data?.yaml ?? '')
    setDiff(null)
    setEditError(null)
    setEditing(true)
  }

  const submitYaml = async (dryRun: boolean) => {
    setBusy(true)
    setEditError(null)
    try {
      const res = await replaceResourceYaml({
        kind,
        namespace,
        name,
        yaml: draft,
        dryRun,
      })
      setDiff(res.diff)
      if (!dryRun) {
        pushToast(`Saved ${kind}/${name}`, 'success')
        setEditing(false)
        setDiff(null)
        await queryClient.invalidateQueries({ queryKey: ['resource-yaml', kind, namespace ?? '', name] })
      }
    } catch (err) {
      setEditError(err instanceof Error ? err.message : 'Update failed')
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="space-y-2">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="text-[10px] font-mono uppercase tracking-wider text-zinc-400">
          {editing ? 'Edit Manifest (Dry-Run required)' : 'Live Manifest (managedFields stripped)'}
        </span>
        <div className="flex items-center gap-1.5">
          {canEdit && !editing && (
            <button
              type="button"
              onClick={startEdit}
              className="inline-flex items-center gap-1 px-2 py-1 rounded-md border border-sky-500/40 bg-sky-500/10 text-sky-700 dark:text-sky-300 text-[11px] font-mono"
            >
              <Edit3 className="w-3 h-3" /> Edit YAML
            </button>
          )}
          <button
            type="button"
            onClick={handleCopy}
            className="inline-flex items-center gap-1 px-2 py-1 rounded-md border border-zinc-200 dark:border-zinc-800 hover:bg-zinc-100 dark:hover:bg-zinc-800 text-[11px] font-mono"
          >
            <Copy className="w-3 h-3" /> Copy YAML
          </button>
        </div>
      </div>

      {editing ? (
        <div className="space-y-2">
          <textarea
            value={draft}
            onChange={(e) => { setDraft(e.target.value); setDiff(null) }}
            rows={18}
            spellCheck={false}
            className="w-full p-2.5 rounded-md border border-zinc-300 dark:border-zinc-700 bg-zinc-950 text-zinc-100 text-[11px] font-mono leading-relaxed"
          />
          {editError && (
            <div className="p-2 rounded-md border border-red-500/30 bg-red-500/5 text-[11px] font-mono text-red-500">
              {editError}
            </div>
          )}
          {diff !== null && <DiffViewer diff={diff} />}
          <div className="flex items-center justify-end gap-1.5">
            <button
              type="button"
              onClick={() => { setEditing(false); setDiff(null); setEditError(null) }}
              className="px-2.5 py-1 rounded-md border border-zinc-300 dark:border-zinc-700 text-[11px] font-mono"
            >
              Cancel
            </button>
            <button
              type="button"
              disabled={busy}
              onClick={() => submitYaml(true)}
              className="inline-flex items-center gap-1 px-2.5 py-1 rounded-md border border-sky-500/40 bg-sky-500/10 text-sky-700 dark:text-sky-300 text-[11px] font-mono"
            >
              <Eye className="w-3 h-3" /> Dry-Run Diff
            </button>
            <button
              type="button"
              disabled={busy || diff === null}
              onClick={() => submitYaml(false)}
              className="inline-flex items-center gap-1 px-2.5 py-1 rounded-md bg-emerald-600 text-white text-[11px] font-mono disabled:opacity-40"
            >
              <Check className="w-3 h-3" /> Save
            </button>
          </div>
        </div>
      ) : (
        <pre className="p-3 rounded-md border border-zinc-200 dark:border-zinc-800 bg-zinc-50 dark:bg-zinc-900/80 text-[11px] font-mono text-zinc-800 dark:text-zinc-200 overflow-x-auto max-h-[420px] leading-relaxed whitespace-pre">
          {data?.yaml ?? ''}
        </pre>
      )}
    </div>
  )
}

export function DeploymentRevisionsTab({
  namespace,
  name,
}: {
  namespace: string
  name: string
}) {
  const { pushToast } = useToast()
  const queryClient = useQueryClient()
  const [previewDiff, setPreviewDiff] = useState<{ rev: number; diff: string } | null>(null)
  const [busyRev, setBusyRev] = useState<number | null>(null)

  const { data, isLoading, error } = useQuery({
    queryKey: ['deployment-revisions', namespace, name],
    queryFn: () => fetchDeploymentRevisions(namespace, name),
    staleTime: 10_000,
    retry: 0,
  })

  const runRollback = async (revision: number, dryRun: boolean) => {
    setBusyRev(revision)
    try {
      const res = await rollbackDeployment(namespace, name, { revision, dryRun })
      if (dryRun) {
        setPreviewDiff({ rev: revision, diff: res.diff })
      } else {
        pushToast(`Rolled back ${namespace}/${name} to rev ${res.targetRevision}`, 'success')
        setPreviewDiff(null)
        await queryClient.invalidateQueries({ queryKey: ['deployment-revisions', namespace, name] })
      }
    } catch (err) {
      pushToast(err instanceof Error ? err.message : 'Rollback failed', 'error')
    } finally {
      setBusyRev(null)
    }
  }

  if (isLoading) {
    return <div className="text-xs font-mono text-zinc-500 py-4">Loading rollout history...</div>
  }
  if (error) {
    return (
      <div className="p-3 rounded-md border border-red-500/30 bg-red-500/5 text-xs font-mono text-red-500">
        {error instanceof Error ? error.message : 'Failed to load revisions'}
      </div>
    )
  }
  if (!data || data.length === 0) {
    return <div className="text-xs font-mono text-zinc-500 py-4">No ReplicaSet revisions found.</div>
  }

  return (
    <div className="space-y-3">
      <div className="flex items-center gap-1.5 text-[10px] font-mono uppercase tracking-wider text-zinc-400">
        <History className="w-3.5 h-3.5" /> ReplicaSet Rollout History
      </div>
      <div className="space-y-2">
        {data.map((r) => (
          <div
            key={r.replicaSet}
            className={`p-2.5 rounded-md border space-y-1.5 font-mono text-[11px] ${
              r.current
                ? 'border-sky-500/40 bg-sky-500/5'
                : 'border-zinc-200 dark:border-zinc-800 bg-zinc-50/50 dark:bg-zinc-900/40'
            }`}
          >
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <span className="font-semibold">rev #{r.revision}</span>
                {r.current && (
                  <span className="px-1.5 py-0.5 rounded bg-sky-500/15 text-sky-700 dark:text-sky-300 text-[10px]">
                    CURRENT
                  </span>
                )}
              </div>
              <span className="text-[10px] text-zinc-500 tabular-nums">
                {r.readyReplicas}/{r.replicas} ready
              </span>
            </div>
            <div className="text-[10px] text-zinc-500 truncate">{r.replicaSet}</div>
            {r.images.map((img) => (
              <div key={img} className="text-[10px] text-zinc-700 dark:text-zinc-300 break-all">
                {img}
              </div>
            ))}
            {!r.current && (
              <div className="pt-1 flex items-center gap-1.5">
                <button
                  type="button"
                  disabled={busyRev === r.revision}
                  onClick={() => runRollback(r.revision, true)}
                  className="inline-flex items-center gap-1 px-2 py-1 rounded border border-zinc-300 dark:border-zinc-700 hover:bg-zinc-100 dark:hover:bg-zinc-800 text-[10px]"
                >
                  <Eye className="w-3 h-3" /> Preview Rollback
                </button>
              </div>
            )}
          </div>
        ))}
      </div>

      {previewDiff && (
        <div className="space-y-2 pt-2 border-t border-zinc-200 dark:border-zinc-800">
          <div className="text-xs font-mono font-semibold">
            Rollback Diff → rev #{previewDiff.rev}
          </div>
          <DiffViewer diff={previewDiff.diff} />
          <div className="flex justify-end gap-1.5">
            <button
              type="button"
              onClick={() => setPreviewDiff(null)}
              className="px-2.5 py-1 rounded-md border border-zinc-300 dark:border-zinc-700 text-[11px] font-mono"
            >
              Cancel
            </button>
            <button
              type="button"
              disabled={busyRev === previewDiff.rev}
              onClick={() => runRollback(previewDiff.rev, false)}
              className="inline-flex items-center gap-1 px-2.5 py-1 rounded-md bg-amber-600 text-white text-[11px] font-mono"
            >
              <RotateCcw className="w-3 h-3" /> Confirm Rollback
            </button>
          </div>
        </div>
      )}
    </div>
  )
}

export function ScaleWorkloadControl({
  kind,
  namespace,
  name,
  currentDesired,
  incidentRef,
}: {
  kind: string
  namespace?: string
  name: string
  currentDesired: number
  incidentRef?: string
}) {
  const { pushToast } = useToast()
  const [replicas, setReplicas] = useState<number>(currentDesired)
  const [confirming, setConfirming] = useState(false)
  const [submitting, setSubmitting] = useState(false)

  if (kind !== 'Deployment' && kind !== 'StatefulSet') return null

  const handleApply = async () => {
    setSubmitting(true)
    try {
      const rec = await requestRemediation({
        action: 'ScaleWorkload',
        targetKind: kind,
        targetNamespace: namespace,
        targetName: name,
        replicas,
        reason: `Scale ${kind}/${name} to ${replicas} replicas from UI`,
        incidentRef,
      })
      pushToast(`Scale ${rec.id}: ${rec.phase}`, 'info')
      setConfirming(false)
    } catch (err) {
      pushToast(err instanceof Error ? err.message : 'Scale request failed', 'error')
    } finally {
      setSubmitting(false)
    }
  }

  return (
    <div className="pt-1 space-y-1.5">
      <div className="flex items-center gap-1.5">
        <span className="text-[11px] font-mono text-zinc-500">Scale:</span>
        <div className="inline-flex items-center rounded-md border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900">
          <button
            type="button"
            onClick={() => setReplicas((r) => Math.max(0, r - 1))}
            className="p-1.5 hover:bg-zinc-100 dark:hover:bg-zinc-800"
            aria-label="Decrease replicas"
          >
            <Minus className="w-3 h-3" />
          </button>
          <span className="px-2.5 text-xs font-mono tabular-nums font-medium">{replicas}</span>
          <button
            type="button"
            onClick={() => setReplicas((r) => Math.min(50, r + 1))}
            className="p-1.5 hover:bg-zinc-100 dark:hover:bg-zinc-800"
            aria-label="Increase replicas"
          >
            <Plus className="w-3 h-3" />
          </button>
        </div>
        {replicas !== currentDesired && !confirming && (
          <button
            type="button"
            onClick={() => setConfirming(true)}
            className="px-2.5 py-1 rounded-md bg-sky-600 text-white hover:bg-sky-700 text-[11px] font-mono"
          >
            Apply ({currentDesired}→{replicas})
          </button>
        )}
      </div>

      {confirming && (
        <div className="p-2.5 rounded-md border border-amber-500/40 bg-amber-500/10 space-y-2">
          <div className="text-[11px] font-mono text-amber-800 dark:text-amber-200">
            Confirm scaling <strong>{kind}/{name}</strong> from {currentDesired} to {replicas} replicas?
          </div>
          <div className="flex items-center gap-2">
            <button
              type="button"
              disabled={submitting}
              onClick={handleApply}
              className="px-2.5 py-1 rounded-md bg-amber-600 text-white hover:bg-amber-700 text-[11px] font-mono disabled:opacity-50"
            >
              {submitting ? 'Submitting...' : 'Confirm Scale'}
            </button>
            <button
              type="button"
              disabled={submitting}
              onClick={() => setConfirming(false)}
              className="px-2 py-1 rounded-md border border-zinc-300 dark:border-zinc-700 text-[11px] font-mono"
            >
              Cancel
            </button>
          </div>
        </div>
      )}
    </div>
  )
}
