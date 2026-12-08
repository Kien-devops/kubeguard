import { useEffect, useState } from 'react'
import { Link } from 'react-router-dom'
import {
  AlertTriangle,
  ArrowDownRight,
  ArrowUpRight,
  Copy,
  FileText,
  RotateCw,
  ShieldAlert,
  Trash2,
  X,
} from 'lucide-react'
import { requestRemediation } from '../../api/client'
import {
  ResourceEventsTab,
  ResourceYamlTab,
  ScaleWorkloadControl,
} from '../../components/ResourceInspectTabs'
import { StatusBadge } from '../../components/StatusBadge'
import { useToast } from '../../components/ToastProvider'
import type { MonitorSnapshot, RemediationAction, TopologyNode } from '../../types'
import { copyTextSafely } from '../../utils/export'
import type { BlastRadiusResult } from './topologyLayout'

interface TopologyInspectorProps {
  node: TopologyNode
  snapshot: MonitorSnapshot
  blast: BlastRadiusResult | null
  allVisibleNodes: TopologyNode[]
  onSelectNode: (id: string) => void
  onClose: () => void
}

const RESTARTABLE_KINDS = new Set(['Deployment', 'StatefulSet', 'DaemonSet'])

export function TopologyInspector({
  node,
  snapshot,
  blast,
  allVisibleNodes,
  onSelectNode,
  onClose,
}: TopologyInspectorProps) {
  const { pushToast } = useToast()
  const [tab, setTab] = useState<'overview' | 'events' | 'yaml'>('overview')
  const [confirmAction, setConfirmAction] = useState<RemediationAction | null>(null)
  const [submitting, setSubmitting] = useState(false)

  useEffect(() => {
    setTab('overview')
    setConfirmAction(null)
  }, [node.id])

  const nodeMap = new Map(allVisibleNodes.map((n) => [n.id, n]))
  const upstreamNodes = blast
    ? Array.from(blast.upstreamIds)
        .map((id) => nodeMap.get(id))
        .filter((n): n is TopologyNode => Boolean(n))
    : []
  const downstreamNodes = blast
    ? Array.from(blast.downstreamIds)
        .map((id) => nodeMap.get(id))
        .filter((n): n is TopologyNode => Boolean(n))
    : []

  const podDetail =
    node.kind === 'Pod'
      ? snapshot.pods.find((p) => p.name === node.name && p.namespace === (node.namespace ?? ''))
      : undefined
  const workloadDetail = ['Deployment', 'StatefulSet', 'DaemonSet', 'Job'].includes(node.kind)
    ? snapshot.workloads.find(
        (w) =>
          w.kind === node.kind && w.name === node.name && w.namespace === (node.namespace ?? ''),
      )
    : undefined
  const serviceDetail =
    node.kind === 'Service'
      ? snapshot.services.find((s) => s.name === node.name && s.namespace === (node.namespace ?? ''))
      : undefined
  const ingressDetail =
    node.kind === 'Ingress'
      ? snapshot.ingresses.find(
          (i) => i.name === node.name && i.namespace === (node.namespace ?? ''),
        )
      : undefined
  const nodeDetail =
    node.kind === 'Node' ? snapshot.nodes.find((n) => n.name === node.name) : undefined
  const pvcDetail =
    node.kind === 'PersistentVolumeClaim'
      ? snapshot.pvcs.find((p) => p.name === node.name && p.namespace === (node.namespace ?? ''))
      : undefined

  const relatedIncident = snapshot.incidents.find((inc) =>
    inc.relatedResources.some(
      (r) =>
        r.kind === node.kind &&
        r.name === node.name &&
        (r.namespace ?? '') === (node.namespace ?? ''),
    ),
  )

  const relatedFindings = snapshot.errors.filter(
    (e) =>
      e.resourceKind === node.kind &&
      e.resourceName === node.name &&
      (e.namespace ?? '') === (node.namespace ?? ''),
  )

  const nsFlag = node.namespace ? ` -n ${node.namespace}` : ''
  const describeCmd = `kubectl describe ${node.kind.toLowerCase()} ${node.name}${nsFlag}`
  const execCmd =
    node.kind === 'Pod' ? `kubectl exec -it ${node.name}${nsFlag} -- /bin/sh` : undefined

  const handleCopy = async (text: string, label: string) => {
    const ok = await copyTextSafely(text)
    pushToast(ok ? `Copied ${label}` : 'Copy failed', ok ? 'success' : 'error')
  }

  const handleRemediation = async (action: RemediationAction) => {
    setSubmitting(true)
    try {
      const rec = await requestRemediation({
        action,
        targetKind: node.kind,
        targetNamespace: node.namespace,
        targetName: node.name,
        reason: `Triggered from Topology Inspector for ${node.kind}/${node.name}`,
        incidentRef: relatedIncident?.id,
      })
      pushToast(`Remediation ${rec.id}: ${rec.phase}`, 'info')
      setConfirmAction(null)
    } catch (err) {
      pushToast(err instanceof Error ? err.message : 'Remediation request failed', 'error')
    } finally {
      setSubmitting(false)
    }
  }

  const canRestart = RESTARTABLE_KINDS.has(node.kind)
  const canDeletePod = node.kind === 'Pod' && !node.healthy

  return (
    <aside className="w-full lg:w-[360px] shrink-0 border-t lg:border-t-0 lg:border-l border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-950 flex flex-col max-h-[calc(100vh-148px)] overflow-hidden">
      {/* Header */}
      <div className="px-4 py-3 border-b border-zinc-200 dark:border-zinc-800 flex items-start justify-between gap-2">
        <div className="min-w-0 space-y-1">
          <div className="flex items-center gap-1.5">
            <StatusBadge
              variant={node.healthy ? 'healthy' : 'critical'}
              label={node.statusLabel ?? (node.healthy ? 'Healthy' : 'Issue')}
            />
            <span className="text-[11px] font-mono uppercase tracking-wider text-zinc-500">
              {node.kind}
            </span>
          </div>
          <h2
            className="text-sm font-mono font-semibold text-zinc-900 dark:text-zinc-100 break-all"
            title={node.namespace ? `${node.namespace}/${node.name}` : node.name}
          >
            {node.name}
          </h2>
          {node.namespace && (
            <div className="text-[11px] font-mono text-zinc-500 dark:text-zinc-400">
              namespace: {node.namespace}
            </div>
          )}
        </div>
        <button
          type="button"
          onClick={onClose}
          className="p-1 rounded-md text-zinc-400 hover:text-zinc-700 dark:hover:text-zinc-200 hover:bg-zinc-100 dark:hover:bg-zinc-800"
          aria-label="Close inspector"
        >
          <X className="w-4 h-4" />
        </button>
      </div>

      {/* Tabs */}
      <div className="px-4 border-b border-zinc-200 dark:border-zinc-800 flex items-center gap-4 text-xs font-mono">
        {(['overview', 'events', 'yaml'] as const).map((t) => (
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

      {/* Scrollable Body */}
      <div className="flex-1 overflow-y-auto p-4 space-y-4 text-xs">
        {tab === 'events' ? (
          <ResourceEventsTab kind={node.kind} namespace={node.namespace} name={node.name} />
        ) : tab === 'yaml' ? (
          <ResourceYamlTab kind={node.kind} namespace={node.namespace} name={node.name} />
        ) : (
          <>
            {/* Quick Actions */}
        <div className="space-y-2">
          <div className="text-[10px] font-mono uppercase tracking-wider text-zinc-400 dark:text-zinc-500">
            Quick Actions
          </div>
          <div className="flex flex-wrap gap-1.5">
            {node.kind === 'Pod' && node.namespace && (
              <>
                <Link
                  to={`/logs?ns=${encodeURIComponent(node.namespace)}&pod=${encodeURIComponent(node.name)}&follow=1`}
                  className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-md bg-sky-600 text-white hover:bg-sky-700 font-mono text-[11px]"
                >
                  <FileText className="w-3.5 h-3.5" /> Live Logs
                </Link>
                {(podDetail?.restarts ?? 0) > 0 && (
                  <Link
                    to={`/logs?ns=${encodeURIComponent(node.namespace)}&pod=${encodeURIComponent(node.name)}&previous=1`}
                    className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-md border border-zinc-300 dark:border-zinc-700 hover:bg-zinc-100 dark:hover:bg-zinc-800 font-mono text-[11px]"
                  >
                    --previous
                  </Link>
                )}
              </>
            )}

            {relatedIncident && (
              <Link
                to={`/incidents/${encodeURIComponent(relatedIncident.id)}`}
                className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-md bg-red-600 text-white hover:bg-red-700 font-mono text-[11px]"
              >
                <ShieldAlert className="w-3.5 h-3.5" /> Incident
              </Link>
            )}

            <button
              type="button"
              onClick={() => handleCopy(describeCmd, 'kubectl describe')}
              className="inline-flex items-center gap-1 px-2 py-1.5 rounded-md border border-zinc-200 dark:border-zinc-800 hover:bg-zinc-100 dark:hover:bg-zinc-800 font-mono text-[11px]"
            >
              <Copy className="w-3 h-3" /> describe
            </button>

            {execCmd && (
              <button
                type="button"
                onClick={() => handleCopy(execCmd, 'kubectl exec')}
                className="inline-flex items-center gap-1 px-2 py-1.5 rounded-md border border-zinc-200 dark:border-zinc-800 hover:bg-zinc-100 dark:hover:bg-zinc-800 font-mono text-[11px]"
              >
                <Copy className="w-3 h-3" /> exec
              </button>
            )}
          </div>

          {/* Safe Opt-In Remediation Controls */}
          {(canRestart || canDeletePod) && (
            <div className="pt-1">
              {confirmAction ? (
                <div className="p-2.5 rounded-md border border-amber-500/40 bg-amber-500/10 space-y-2">
                  <div className="text-[11px] font-mono text-amber-800 dark:text-amber-200">
                    Confirm <strong>{confirmAction}</strong> on {node.kind}/{node.name}?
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
                  {canRestart && (
                    <button
                      type="button"
                      onClick={() => setConfirmAction('RestartRollout')}
                      className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-md border border-zinc-300 dark:border-zinc-700 hover:border-amber-500/50 hover:text-amber-700 dark:hover:text-amber-300 font-mono text-[11px]"
                    >
                      <RotateCw className="w-3 h-3" /> Restart Rollout
                    </button>
                  )}
                  {canDeletePod && (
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

          {workloadDetail && (
            <ScaleWorkloadControl
              kind={node.kind}
              namespace={node.namespace}
              name={node.name}
              currentDesired={workloadDetail.desired}
              incidentRef={relatedIncident?.id}
            />
          )}
        </div>

        {/* Live Resource Details */}
        {(podDetail || workloadDetail || serviceDetail || ingressDetail || nodeDetail || pvcDetail) && (
          <div className="space-y-1.5">
            <div className="text-[10px] font-mono uppercase tracking-wider text-zinc-400 dark:text-zinc-500">
              Runtime Details
            </div>
            <div className="rounded-md border border-zinc-200 dark:border-zinc-800 divide-y divide-zinc-100 dark:divide-zinc-800/80 font-mono text-[11px]">
              {podDetail && (
                <>
                  <DetailRow label="Phase" value={podDetail.phase} />
                  <DetailRow label="Ready" value={podDetail.ready} />
                  <DetailRow label="Restarts" value={String(podDetail.restarts)} />
                  <DetailRow label="Node" value={podDetail.nodeName ?? 'unscheduled'} />
                  {podDetail.cpuUsage && <DetailRow label="CPU Usage" value={podDetail.cpuUsage} />}
                  {podDetail.memoryUsage && (
                    <DetailRow label="Mem Usage" value={podDetail.memoryUsage} />
                  )}
                  <DetailRow label="Containers" value={podDetail.containers.join(', ') || '-'} />
                  {podDetail.issue && <DetailRow label="Issue" value={podDetail.issue} alert />}
                </>
              )}
              {workloadDetail && (
                <>
                  <DetailRow
                    label="Replicas"
                    value={`${workloadDetail.ready} / ${workloadDetail.desired} ready`}
                  />
                  {workloadDetail.issue && (
                    <DetailRow label="Issue" value={workloadDetail.issue} alert />
                  )}
                </>
              )}
              {serviceDetail && (
                <>
                  <DetailRow label="Type" value={serviceDetail.serviceType} />
                  <DetailRow label="ClusterIP" value={serviceDetail.clusterIp} />
                  <DetailRow label="Ready Endpoints" value={String(serviceDetail.readyEndpoints)} />
                </>
              )}
              {ingressDetail && (
                <>
                  <DetailRow label="Hosts" value={ingressDetail.hosts.join(', ') || '-'} />
                  <DetailRow
                    label="Backends"
                    value={ingressDetail.backendServices.join(', ') || '-'}
                  />
                  {ingressDetail.probeStatus !== undefined && (
                    <DetailRow
                      label="HTTP Probe"
                      value={`HTTP ${ingressDetail.probeStatus} (${ingressDetail.probeLatencyMs ?? 0}ms)`}
                      alert={ingressDetail.probeOk === false}
                    />
                  )}
                  {ingressDetail.issue && (
                    <DetailRow label="Issue" value={ingressDetail.issue} alert />
                  )}
                </>
              )}
              {nodeDetail && (
                <>
                  <DetailRow label="CPU Usage" value={nodeDetail.cpuUsage ?? 'n/a'} />
                  <DetailRow label="CPU Allocatable" value={nodeDetail.cpuAllocatable} />
                  <DetailRow label="Mem Usage" value={nodeDetail.memoryUsage ?? 'n/a'} />
                  <DetailRow label="Mem Allocatable" value={nodeDetail.memoryAllocatable} />
                  {nodeDetail.conditions.length > 0 && (
                    <DetailRow label="Conditions" value={nodeDetail.conditions.join(', ')} alert />
                  )}
                </>
              )}
              {pvcDetail && (
                <>
                  <DetailRow label="Phase" value={pvcDetail.phase} />
                  <DetailRow label="Capacity" value={pvcDetail.capacity ?? '-'} />
                  <DetailRow label="StorageClass" value={pvcDetail.storageClass ?? '-'} />
                </>
              )}
            </div>
          </div>
        )}

        {/* Active Findings */}
        {relatedFindings.length > 0 && (
          <div className="space-y-1.5">
            <div className="text-[10px] font-mono uppercase tracking-wider text-red-500 flex items-center gap-1">
              <AlertTriangle className="w-3 h-3" /> Active Findings ({relatedFindings.length})
            </div>
            <div className="space-y-1.5">
              {relatedFindings.slice(0, 4).map((f) => (
                <div
                  key={f.id}
                  className="p-2 rounded-md border border-red-500/30 bg-red-500/5 text-[11px] font-mono space-y-1"
                >
                  <div className="font-medium text-red-700 dark:text-red-300">{f.symptom}</div>
                  {f.impact && <div className="text-zinc-500 dark:text-zinc-400">{f.impact}</div>}
                </div>
              ))}
            </div>
          </div>
        )}

        {/* Multi-Hop Blast Radius Lists */}
        <div className="space-y-3">
          <div className="space-y-1.5">
            <div className="text-[10px] font-mono uppercase tracking-wider text-zinc-400 dark:text-zinc-500 flex items-center gap-1">
              <ArrowUpRight className="w-3 h-3 text-amber-500" /> Upstream Affected (
              {upstreamNodes.length})
            </div>
            {upstreamNodes.length === 0 ? (
              <div className="text-[11px] font-mono text-zinc-400">None</div>
            ) : (
              <div className="space-y-1">
                {upstreamNodes.map((n) => (
                  <button
                    key={n.id}
                    type="button"
                    onClick={() => onSelectNode(n.id)}
                    className="w-full text-left px-2.5 py-1.5 rounded-md border border-zinc-200 dark:border-zinc-800 hover:border-sky-500/50 flex items-center justify-between gap-2 font-mono text-[11px]"
                  >
                    <span className="truncate">
                      <span className="text-zinc-400">{n.kind}:</span> {n.name}
                    </span>
                    <span
                      className={`w-1.5 h-1.5 rounded-full shrink-0 ${
                        n.healthy ? 'bg-emerald-500' : 'bg-red-500'
                      }`}
                    />
                  </button>
                ))}
              </div>
            )}
          </div>

          <div className="space-y-1.5">
            <div className="text-[10px] font-mono uppercase tracking-wider text-zinc-400 dark:text-zinc-500 flex items-center gap-1">
              <ArrowDownRight className="w-3 h-3 text-sky-500" /> Downstream Dependencies (
              {downstreamNodes.length})
            </div>
            {downstreamNodes.length === 0 ? (
              <div className="text-[11px] font-mono text-zinc-400">None</div>
            ) : (
              <div className="space-y-1">
                {downstreamNodes.map((n) => (
                  <button
                    key={n.id}
                    type="button"
                    onClick={() => onSelectNode(n.id)}
                    className="w-full text-left px-2.5 py-1.5 rounded-md border border-zinc-200 dark:border-zinc-800 hover:border-sky-500/50 flex items-center justify-between gap-2 font-mono text-[11px]"
                  >
                    <span className="truncate">
                      <span className="text-zinc-400">{n.kind}:</span> {n.name}
                    </span>
                    <span
                      className={`w-1.5 h-1.5 rounded-full shrink-0 ${
                        n.healthy ? 'bg-emerald-500' : 'bg-red-500'
                      }`}
                    />
                  </button>
                ))}
              </div>
            )}
          </div>
        </div>
          </>
        )}
      </div>
    </aside>
  )
}

function DetailRow({ label, value, alert }: { label: string; value: string; alert?: boolean }) {
  return (
    <div className="px-2.5 py-1.5 flex items-start justify-between gap-3">
      <span className="text-zinc-500 shrink-0">{label}</span>
      <span
        className={`text-right break-all tabular-nums ${
          alert ? 'text-red-600 dark:text-red-400 font-medium' : 'text-zinc-800 dark:text-zinc-200'
        }`}
      >
        {value}
      </span>
    </div>
  )
}
