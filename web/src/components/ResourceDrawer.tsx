import { useEffect, useState, type ReactNode } from 'react'
import { Link } from 'react-router-dom'
import { useQuery } from '@tanstack/react-query'
import { Copy, Edit3, FileText, GitBranch, RotateCw, TerminalSquare, Trash2, X } from 'lucide-react'
import { fetchPolicies, requestRemediation } from '../api/client'
import { PodTerminalModal } from '../features/exec/PodTerminalModal'
import { DeleteResourceModal } from '../features/mutations/DeleteResourceModal'
import { QuickEditModal } from '../features/mutations/QuickEditModal'
import {
  DeploymentRevisionsTab,
  ResourceEventsTab,
  ResourceYamlTab,
  ScaleWorkloadControl,
} from './ResourceInspectTabs'
import { StatusBadge } from './StatusBadge'
import { useToast } from './ToastProvider'
import type { RemediationAction } from '../types'
import { copyTextSafely } from '../utils/export'

export interface ResourceDrawerDetail {
  label: string
  value: string
  alert?: boolean
}

export interface ResourceDrawerTarget {
  kind: string
  name: string
  namespace?: string
  healthy: boolean
  statusLabel: string
  topologyId: string
  topologyPreset?: 'traffic' | 'compute' | 'full'
  details: ResourceDrawerDetail[]
  canRestart?: boolean
  canDeletePod?: boolean
  canScale?: boolean
  currentDesired?: number
  restarts?: number
  containers?: string[]
  extra?: ReactNode
}

export function ResourceDrawer({
  target,
  onClose,
}: {
  target: ResourceDrawerTarget | null
  onClose: () => void
}) {
  const { pushToast } = useToast()
  const [tab, setTab] = useState<'overview' | 'events' | 'yaml' | 'revisions'>('overview')
  const [confirmAction, setConfirmAction] = useState<RemediationAction | null>(null)
  const [submitting, setSubmitting] = useState(false)
  const [deleteOpen, setDeleteOpen] = useState(false)
  const [quickEditOpen, setQuickEditOpen] = useState(false)
  const [terminalOpen, setTerminalOpen] = useState(false)

  const { data: policies } = useQuery({
    queryKey: ['policies'],
    queryFn: fetchPolicies,
    staleTime: 15_000,
  })
  const mutationsEnabled = Boolean(policies?.mutations?.effectiveEnabled)
  const execEnabled = Boolean(policies?.mutations?.execEnabled)

  useEffect(() => {
    setConfirmAction(null)
    setTab('overview')
  }, [target?.topologyId])

  useEffect(() => {
    if (!target) return
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose()
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [target, onClose])

  if (!target) return null

  const nsFlag = target.namespace ? ` -n ${target.namespace}` : ''
  const describeCmd = `kubectl describe ${target.kind.toLowerCase()} ${target.name}${nsFlag}`
  const execCmd =
    target.kind === 'Pod' ? `kubectl exec -it ${target.name}${nsFlag} -- /bin/sh` : undefined

  const topologyUrl = `/topology?focus=${encodeURIComponent(target.topologyId)}&preset=${
    target.topologyPreset ?? 'traffic'
  }${target.namespace ? `&ns=${encodeURIComponent(target.namespace)}` : ''}`

  const handleCopy = async (text: string, label: string) => {
    const ok = await copyTextSafely(text)
    pushToast(ok ? `Copied ${label}` : 'Copy failed', ok ? 'success' : 'error')
  }

  const handleRemediation = async (action: RemediationAction) => {
    setSubmitting(true)
    try {
      const rec = await requestRemediation({
        action,
        targetKind: target.kind,
        targetNamespace: target.namespace,
        targetName: target.name,
        reason: `Requested from Resource Inspector for ${target.kind}/${target.name}`,
      })
      pushToast(`Remediation ${rec.id}: ${rec.phase}`, 'info')
      setConfirmAction(null)
    } catch (err) {
      pushToast(err instanceof Error ? err.message : 'Remediation request failed', 'error')
    } finally {
      setSubmitting(false)
    }
  }

  return (
    <div className="fixed inset-0 z-40 flex justify-end">
      <div className="fixed inset-0 bg-black/40" onClick={onClose} />
      <aside className="relative z-50 w-full max-w-md bg-white dark:bg-zinc-950 border-l border-zinc-200 dark:border-zinc-800 h-full flex flex-col">
        {/* Header */}
        <div className="px-4 py-3.5 border-b border-zinc-200 dark:border-zinc-800 flex items-start justify-between gap-2">
          <div className="min-w-0 space-y-1">
            <div className="flex items-center gap-2">
              <StatusBadge
                variant={target.healthy ? 'healthy' : 'critical'}
                label={target.statusLabel}
              />
              <span className="text-[11px] font-mono uppercase tracking-wider text-zinc-500">
                {target.kind}
              </span>
            </div>
            <h2 className="text-sm font-mono font-semibold text-zinc-900 dark:text-zinc-100 break-all">
              {target.name}
            </h2>
            {target.namespace && (
              <div className="text-[11px] font-mono text-zinc-500">
                namespace: {target.namespace}
              </div>
            )}
          </div>
          <button
            type="button"
            onClick={onClose}
            className="p-1 rounded-md text-zinc-400 hover:text-zinc-700 dark:hover:text-zinc-200 hover:bg-zinc-100 dark:hover:bg-zinc-800"
            aria-label="Close drawer"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Tabs */}
        <div className="px-4 border-b border-zinc-200 dark:border-zinc-800 flex items-center gap-4 text-xs font-mono">
          {([
            'overview',
            'events',
            'yaml',
            ...(target.kind === 'Deployment' && target.namespace ? ['revisions'] : []),
          ] as Array<'overview' | 'events' | 'yaml' | 'revisions'>).map((t) => (
            <button
              key={t}
              type="button"
              onClick={() => setTab(t)}
              className={`py-2 border-b-2 capitalize transition-colors ${
                tab === t
                  ? 'border-sky-500 text-sky-600 dark:text-sky-400 font-medium'
                  : 'border-transparent text-zinc-500 hover:text-zinc-800 dark:hover:text-zinc-200'
              }`}
            >
              {t === 'yaml' ? 'YAML' : t}
            </button>
          ))}
        </div>

        {/* Body */}
        <div className="flex-1 overflow-y-auto p-4 space-y-4 text-xs">
          {tab === 'events' ? (
            <ResourceEventsTab
              kind={target.kind}
              namespace={target.namespace}
              name={target.name}
            />
          ) : tab === 'yaml' ? (
            <ResourceYamlTab
              kind={target.kind}
              namespace={target.namespace}
              name={target.name}
            />
          ) : tab === 'revisions' && target.namespace ? (
            <DeploymentRevisionsTab namespace={target.namespace} name={target.name} />
          ) : (
            <>
              {/* Quick Actions */}
          <div className="space-y-2">
            <div className="text-[10px] font-mono uppercase tracking-wider text-zinc-400">
              Actions
            </div>
            <div className="flex flex-wrap gap-1.5">
              <Link
                to={topologyUrl}
                onClick={onClose}
                className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-md bg-zinc-900 text-white dark:bg-zinc-100 dark:text-zinc-900 hover:opacity-90 font-mono text-[11px]"
              >
                <GitBranch className="w-3.5 h-3.5" /> Inspect in Topology
              </Link>

              {target.kind === 'Pod' && target.namespace && (
                <>
                  <Link
                    to={`/logs?ns=${encodeURIComponent(target.namespace)}&pod=${encodeURIComponent(target.name)}&follow=1`}
                    onClick={onClose}
                    className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-md bg-sky-600 text-white hover:bg-sky-700 font-mono text-[11px]"
                  >
                    <FileText className="w-3.5 h-3.5" /> Live Logs
                  </Link>
                  {(target.restarts ?? 0) > 0 && (
                    <Link
                      to={`/logs?ns=${encodeURIComponent(target.namespace)}&pod=${encodeURIComponent(target.name)}&previous=1`}
                      onClick={onClose}
                      className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-md border border-zinc-300 dark:border-zinc-700 hover:bg-zinc-100 dark:hover:bg-zinc-800 font-mono text-[11px]"
                    >
                      --previous
                    </Link>
                  )}
                </>
              )}

              <button
                type="button"
                onClick={() => handleCopy(describeCmd, 'kubectl describe')}
                className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-md border border-zinc-200 dark:border-zinc-800 hover:bg-zinc-100 dark:hover:bg-zinc-800 font-mono text-[11px]"
              >
                <Copy className="w-3 h-3" /> describe
              </button>

              {execCmd && (
                <button
                  type="button"
                  onClick={() => handleCopy(execCmd, 'kubectl exec')}
                  className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-md border border-zinc-200 dark:border-zinc-800 hover:bg-zinc-100 dark:hover:bg-zinc-800 font-mono text-[11px]"
                >
                  <Copy className="w-3 h-3" /> exec
                </button>
              )}

              {mutationsEnabled && execEnabled && target.kind === 'Pod' && target.namespace && (
                <button
                  type="button"
                  onClick={() => setTerminalOpen(true)}
                  className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-md border border-emerald-500/40 bg-emerald-500/10 text-emerald-700 dark:text-emerald-300 font-mono text-[11px]"
                >
                  <TerminalSquare className="w-3 h-3" /> Shell
                </button>
              )}

              {mutationsEnabled &&
                ['Deployment', 'StatefulSet', 'DaemonSet', 'ConfigMap'].includes(target.kind) && (
                  <button
                    type="button"
                    onClick={() => setQuickEditOpen(true)}
                    className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-md border border-sky-500/40 bg-sky-500/10 text-sky-700 dark:text-sky-300 font-mono text-[11px]"
                  >
                    <Edit3 className="w-3 h-3" /> Quick Edit
                  </button>
                )}

              {mutationsEnabled && target.kind !== 'Node' && target.kind !== 'Secret' && (
                <button
                  type="button"
                  onClick={() => setDeleteOpen(true)}
                  className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-md border border-red-500/40 text-red-600 dark:text-red-400 hover:bg-red-500/10 font-mono text-[11px]"
                >
                  <Trash2 className="w-3 h-3" /> Delete
                </button>
              )}
            </div>

            {(target.canRestart || target.canDeletePod) && (
              <div className="pt-1">
                {confirmAction ? (
                  <div className="p-2.5 rounded-md border border-amber-500/40 bg-amber-500/10 space-y-2">
                    <div className="text-[11px] font-mono text-amber-800 dark:text-amber-200">
                      Confirm <strong>{confirmAction}</strong> on {target.kind}/{target.name}?
                    </div>
                    <div className="flex items-center gap-2">
                      <button
                        type="button"
                        disabled={submitting}
                        onClick={() => handleRemediation(confirmAction)}
                        className="px-2.5 py-1 rounded-md bg-amber-600 text-white hover:bg-amber-700 text-[11px] font-mono disabled:opacity-50"
                      >
                        {submitting ? 'Submitting...' : 'Confirm'}
                      </button>
                      <button
                        type="button"
                        disabled={submitting}
                        onClick={() => setConfirmAction(null)}
                        className="px-2 py-1 rounded-md border border-zinc-300 dark:border-zinc-700 text-[11px] font-mono"
                      >
                        Cancel
                      </button>
                    </div>
                  </div>
                ) : (
                  <div className="flex flex-wrap gap-1.5">
                    {target.canRestart && (
                      <button
                        type="button"
                        onClick={() => setConfirmAction('RestartRollout')}
                        className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-md border border-zinc-300 dark:border-zinc-700 hover:border-amber-500/50 hover:text-amber-700 dark:hover:text-amber-300 font-mono text-[11px]"
                      >
                        <RotateCw className="w-3 h-3" /> Restart Rollout
                      </button>
                    )}
                    {target.canDeletePod && (
                      <button
                        type="button"
                        onClick={() => setConfirmAction('DeleteFailedPod')}
                        className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-md border border-red-500/40 text-red-700 dark:text-red-300 hover:bg-red-500/10 font-mono text-[11px]"
                      >
                        <Trash2 className="w-3 h-3" /> Delete Failed Pod
                      </button>
                    )}
                  </div>
                )}
              </div>
            )}
            {target.canScale && typeof target.currentDesired === 'number' && (
              <ScaleWorkloadControl
                kind={target.kind}
                namespace={target.namespace}
                name={target.name}
                currentDesired={target.currentDesired}
              />
            )}
          </div>

          {/* Details */}
          <div className="space-y-1.5">
            <div className="text-[10px] font-mono uppercase tracking-wider text-zinc-400">
              Metadata &amp; Runtime
            </div>
            <div className="rounded-md border border-zinc-200 dark:border-zinc-800 divide-y divide-zinc-100 dark:divide-zinc-800/80 font-mono text-[11px]">
              {target.details.map((d) => (
                <div key={d.label} className="px-3 py-2 flex items-start justify-between gap-3">
                  <span className="text-zinc-500 shrink-0">{d.label}</span>
                  <span
                    className={`text-right break-all tabular-nums ${
                      d.alert
                        ? 'text-red-600 dark:text-red-400 font-medium'
                        : 'text-zinc-800 dark:text-zinc-200'
                    }`}
                  >
                    {d.value}
                  </span>
                </div>
              ))}
            </div>
          </div>

          {target.extra}
            </>
          )}
        </div>
      </aside>
      <DeleteResourceModal
        open={deleteOpen}
        kind={target.kind}
        namespace={target.namespace}
        name={target.name}
        onClose={() => setDeleteOpen(false)}
        onDeleted={onClose}
      />
      <QuickEditModal
        open={quickEditOpen}
        kind={target.kind}
        namespace={target.namespace}
        name={target.name}
        onClose={() => setQuickEditOpen(false)}
      />
      {target.kind === 'Pod' && target.namespace && (
        <PodTerminalModal
          open={terminalOpen}
          namespace={target.namespace}
          podName={target.name}
          containers={target.containers ?? []}
          onClose={() => setTerminalOpen(false)}
        />
      )}
    </div>
  )
}
