import { useState } from 'react'
import { Link, useParams } from 'react-router-dom'
import { ArrowLeft, BellOff, BellRing, Copy, ShieldAlert, Terminal } from 'lucide-react'
import {
  explainIncident,
  requestRemediation,
  silenceIncident,
  unsilenceIncident,
  type AiExplainResponse,
} from '../../api/client'
import { EmptyState } from '../../components/Skeleton'
import { StatusBadge } from '../../components/StatusBadge'
import { useToast } from '../../components/ToastProvider'
import type { MonitorSnapshot, RemediationAction } from '../../types'
import { copyTextSafely } from '../../utils/export'

interface IncidentDetailPageProps {
  snapshot: MonitorSnapshot
}

export function IncidentDetailPage({ snapshot }: IncidentDetailPageProps) {
  const { id } = useParams<{ id: string }>()
  const { pushToast } = useToast()
  const [submitting, setSubmitting] = useState(false)
  const [explaining, setExplaining] = useState(false)
  const [silencing, setSilencing] = useState(false)
  const [aiResult, setAiResult] = useState<AiExplainResponse | null>(null)
  const [aiError, setAiError] = useState<string | null>(null)

  const incident = snapshot.incidents.find((i) => i.id === id)
  if (!incident) {
    return (
      <div className="space-y-4">
        <Link
          to="/incidents"
          className="inline-flex items-center gap-1.5 text-xs font-mono text-sky-600 dark:text-sky-400 hover:underline"
        >
          <ArrowLeft className="w-3.5 h-3.5" /> Back to Incidents
        </Link>
        <EmptyState
          title="Incident not found"
          description="This incident may have been resolved or its ID is no longer active."
        />
      </div>
    )
  }

  const relatedFindings = snapshot.errors.filter((e) => incident.findingRefs.includes(e.id))
  const topCandidate = incident.rootCauseCandidates[0]

  const relatedIds = new Set(
    incident.relatedResources.map((r) =>
      r.namespace ? `${r.kind}:${r.namespace}/${r.name}` : `${r.kind}:${r.name}`,
    ),
  )
  const localEdges = snapshot.topology.edges.filter(
    (e) => relatedIds.has(e.from) || relatedIds.has(e.to),
  )

  const handleCopy = async (text: string) => {
    const ok = await copyTextSafely(text)
    pushToast(ok ? 'Copied to clipboard' : 'Copy failed', ok ? 'success' : 'error')
  }

  const handleAiExplain = async () => {
    setExplaining(true)
    setAiError(null)
    try {
      const res = await explainIncident(incident.id)
      setAiResult(res)
    } catch (err) {
      setAiError(err instanceof Error ? err.message : 'AI Explain failed')
    } finally {
      setExplaining(false)
    }
  }

  const handleRequestRemediation = async (action: RemediationAction) => {
    const target = incident.relatedResources[0]
    if (!target) return
    setSubmitting(true)
    try {
      const rec = await requestRemediation({
        action,
        targetKind: target.kind,
        targetNamespace: target.namespace,
        targetName: target.name,
        reason: `Requested from Incident ${incident.id}`,
        incidentRef: incident.id,
      })
      pushToast(`Remediation ${rec.id}: ${rec.phase}`, 'info')
    } catch (err) {
      pushToast(err instanceof Error ? err.message : 'Remediation request failed', 'error')
    } finally {
      setSubmitting(false)
    }
  }

  const handleSilenceToggle = async (durationSeconds?: number) => {
    setSilencing(true)
    try {
      if (incident.silenced) {
        await unsilenceIncident(incident.id)
        pushToast('Incident unsilenced', 'info')
      } else {
        await silenceIncident(incident.id, {
          durationSeconds,
          reason: `Silenced from Incident ${incident.id}`,
        })
        pushToast(
          durationSeconds
            ? `Incident silenced for ${Math.round(durationSeconds / 3600)}h`
            : 'Incident silenced permanently',
          'success',
        )
      }
    } catch (err) {
      pushToast(err instanceof Error ? err.message : 'Silence update failed', 'error')
    } finally {
      setSilencing(false)
    }
  }

  return (
    <div className="space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <Link
          to="/incidents"
          className="inline-flex items-center gap-1.5 text-xs font-mono text-sky-600 dark:text-sky-400 hover:underline"
        >
          <ArrowLeft className="w-3.5 h-3.5" /> Back to Incidents
        </Link>
        <span className="text-[11px] font-mono text-zinc-500 dark:text-zinc-400">
          ID: {incident.id} · FP: {incident.fingerprint}
        </span>
      </div>

      {/* Header Card */}
      <div className="rounded border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/70 p-4 space-y-3">
        <div className="flex flex-wrap items-center gap-2">
          <StatusBadge
            variant={incident.severity === 'Critical' ? 'critical' : 'warning'}
            label={incident.severity}
          />
          <StatusBadge variant="info" label={incident.phase} />
          <StatusBadge variant="neutral" label={`Confidence ${incident.confidence}%`} />
          {incident.silenced && (
            <StatusBadge
              variant="info"
              label={
                incident.silencedUntil
                  ? `Silenced until ${new Date(incident.silencedUntil).toLocaleString()}`
                  : 'Silenced'
              }
            />
          )}
          <span className="text-xs font-mono text-zinc-500 dark:text-zinc-400">
            ns: {incident.namespace ?? 'cluster'}
          </span>
          <div className="ml-auto flex items-center gap-1.5 text-[11px] font-mono">
            {incident.silenced ? (
              <button
                type="button"
                disabled={silencing}
                onClick={() => handleSilenceToggle()}
                className="inline-flex items-center gap-1 px-2 py-1 rounded-md border border-zinc-300 dark:border-zinc-700 hover:bg-zinc-100 dark:hover:bg-zinc-800"
              >
                <BellRing className="w-3 h-3" /> Unmute
              </button>
            ) : (
              <>
                <button
                  type="button"
                  disabled={silencing}
                  onClick={() => handleSilenceToggle(3600)}
                  className="inline-flex items-center gap-1 px-2 py-1 rounded-md border border-zinc-300 dark:border-zinc-700 hover:bg-zinc-100 dark:hover:bg-zinc-800"
                >
                  <BellOff className="w-3 h-3" /> Mute 1h
                </button>
                <button
                  type="button"
                  disabled={silencing}
                  onClick={() => handleSilenceToggle(86400)}
                  className="px-2 py-1 rounded-md border border-zinc-300 dark:border-zinc-700 hover:bg-zinc-100 dark:hover:bg-zinc-800"
                >
                  24h
                </button>
                <button
                  type="button"
                  disabled={silencing}
                  onClick={() => handleSilenceToggle(undefined)}
                  className="px-2 py-1 rounded-md border border-zinc-300 dark:border-zinc-700 hover:bg-zinc-100 dark:hover:bg-zinc-800"
                >
                  Mute
                </button>
              </>
            )}
          </div>
        </div>
        <h1 className="text-base font-semibold text-zinc-900 dark:text-zinc-100">
          {incident.title}
        </h1>
        <div className="text-xs font-mono text-zinc-500 dark:text-zinc-400">
          Window: {incident.timelineStart} → {incident.timelineEnd}
        </div>
        {incident.relatedResources[0] && (
          <div className="flex flex-wrap items-center gap-2 pt-1">
            {(() => {
              const t = incident.relatedResources[0]
              const nsFlag = t.namespace ? ` -n ${t.namespace}` : ''
              const cmds = [
                {
                  label: 'Copy describe',
                  cmd: `kubectl describe ${t.kind.toLowerCase()} ${t.name}${nsFlag}`,
                },
                ...(t.kind === 'Pod'
                  ? [
                      {
                        label: 'Copy logs --previous',
                        cmd: `kubectl logs --previous ${t.name}${nsFlag}`,
                      },
                      {
                        label: 'Copy exec',
                        cmd: `kubectl exec -it ${t.name}${nsFlag} -- /bin/sh`,
                      },
                    ]
                  : []),
              ]
              return cmds.map((c) => (
                <button
                  key={c.label}
                  type="button"
                  onClick={() => handleCopy(c.cmd)}
                  className="inline-flex items-center gap-1 px-2 py-1 rounded border border-zinc-300 dark:border-zinc-700 text-[11px] font-mono hover:bg-zinc-100 dark:hover:bg-zinc-800"
                >
                  <Copy className="w-3 h-3" /> {c.label}
                </button>
              ))
            })()}
            <button
              type="button"
              disabled={explaining}
              onClick={handleAiExplain}
              className="inline-flex items-center gap-1 px-2.5 py-1 rounded border border-sky-500/40 bg-sky-500/10 text-sky-700 dark:text-sky-300 text-[11px] font-mono hover:bg-sky-500/20 disabled:opacity-50"
            >
              <Terminal className="w-3 h-3" /> {explaining ? 'Analyzing...' : 'AI Explain'}
            </button>
          </div>
        )}
      </div>

      {(aiResult || aiError) && (
        <div className="rounded border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/70 p-4 space-y-2">
          <div className="flex items-center justify-between text-xs font-mono text-zinc-500">
            <span>
              AI Diagnostics{' '}
              {aiResult ? `(${aiResult.provider}/${aiResult.model} · redacted ${aiResult.redactedCount} secrets/IPs)` : ''}
            </span>
          </div>
          {aiError ? (
            <div className="text-xs font-mono text-amber-700 dark:text-amber-300">{aiError}</div>
          ) : (
            <pre className="text-xs font-mono whitespace-pre-wrap leading-relaxed text-zinc-800 dark:text-zinc-200">
              {aiResult?.explanation}
            </pre>
          )}
        </div>
      )}

      {/* Root Cause Analysis */}
      <div className="grid grid-cols-1 lg:grid-cols-3 gap-4">
        <div className="lg:col-span-2 rounded border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/70 p-4 space-y-3">
          <h2 className="text-xs font-mono uppercase tracking-wider text-zinc-500 dark:text-zinc-400">
            Deterministic Root Cause Analysis
          </h2>
          {topCandidate && (
            <div className="space-y-2">
              <div className="text-sm font-medium text-zinc-900 dark:text-zinc-100">
                {topCandidate.summary}
              </div>
              <p className="text-xs text-zinc-600 dark:text-zinc-300 leading-relaxed">
                {topCandidate.explanation}
              </p>
              <div className="space-y-1 pt-1">
                <div className="text-[11px] font-mono text-zinc-500">Supporting Evidence:</div>
                <ul className="list-disc list-inside text-xs font-mono text-zinc-700 dark:text-zinc-300 space-y-0.5">
                  {topCandidate.evidence.map((ev, idx) => (
                    <li key={idx}>{ev}</li>
                  ))}
                </ul>
              </div>
            </div>
          )}

          {incident.alternativeHypotheses.length > 0 && (
            <div className="pt-2 border-t border-zinc-200 dark:border-zinc-800">
              <div className="text-[11px] font-mono text-zinc-500 mb-1">Alternative Hypotheses:</div>
              <ul className="list-disc list-inside text-xs text-zinc-600 dark:text-zinc-400 space-y-0.5">
                {incident.alternativeHypotheses.map((alt, i) => (
                  <li key={i}>{alt}</li>
                ))}
              </ul>
            </div>
          )}
        </div>

        {/* Suggested Checks & Remediation */}
        <div className="rounded border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/70 p-4 space-y-3">
          <h2 className="text-xs font-mono uppercase tracking-wider text-zinc-500 dark:text-zinc-400">
            Suggested kubectl Checks
          </h2>
          <div className="space-y-1.5">
            {incident.suggestedChecks.map((cmd, idx) => (
              <div
                key={idx}
                className="flex items-center justify-between gap-2 px-2.5 py-1.5 rounded bg-zinc-100 dark:bg-zinc-950 border border-zinc-200 dark:border-zinc-800 text-[11px] font-mono"
              >
                <span className="truncate">{cmd}</span>
                <button
                  type="button"
                  onClick={() => handleCopy(cmd)}
                  className="shrink-0 text-zinc-500 hover:text-zinc-900 dark:hover:text-zinc-100"
                  title="Copy command"
                >
                  <Copy className="w-3.5 h-3.5" />
                </button>
              </div>
            ))}
          </div>

          <div className="pt-2 border-t border-zinc-200 dark:border-zinc-800 space-y-2">
            <div className="flex items-center gap-1.5 text-[11px] font-mono text-zinc-500">
              <ShieldAlert className="w-3.5 h-3.5" />
              <span>Remediation (Approval Required)</span>
            </div>
            <div className="flex flex-wrap gap-1.5">
              <button
                type="button"
                disabled={submitting}
                onClick={() => handleRequestRemediation('RerunCollection')}
                className="px-2.5 py-1 rounded border border-zinc-300 dark:border-zinc-700 text-xs font-mono hover:bg-zinc-100 dark:hover:bg-zinc-800 disabled:opacity-50"
              >
                Request Rescan
              </button>
              <button
                type="button"
                disabled={submitting}
                onClick={() => handleRequestRemediation('RestartRollout')}
                className="px-2.5 py-1 rounded border border-zinc-300 dark:border-zinc-700 text-xs font-mono hover:bg-zinc-100 dark:hover:bg-zinc-800 disabled:opacity-50"
              >
                Request Rollout Restart
              </button>
            </div>
          </div>
        </div>
      </div>

      {/* Evidence Timeline & Dependency Links */}
      <div className="grid grid-cols-1 lg:grid-cols-2 gap-4">
        <div className="rounded border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/70 p-4 space-y-3">
          <h2 className="text-xs font-mono uppercase tracking-wider text-zinc-500 dark:text-zinc-400">
            Evidence Timeline ({incident.timeline.length})
          </h2>
          <div className="space-y-2 max-h-72 overflow-y-auto pr-1">
            {incident.timeline.map((ev, i) => (
              <div
                key={i}
                className="border-l-2 border-sky-500/50 pl-3 py-1 space-y-0.5 text-xs"
              >
                <div className="flex items-center justify-between text-[11px] font-mono text-zinc-500">
                  <span>
                    {ev.source} · {ev.title}
                  </span>
                  <span>{ev.timestamp}</span>
                </div>
                <div className="text-zinc-800 dark:text-zinc-200 font-mono text-[11px] break-words">
                  {ev.detail}
                </div>
              </div>
            ))}
          </div>
        </div>

        <div className="rounded border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/70 p-4 space-y-3">
          <h2 className="text-xs font-mono uppercase tracking-wider text-zinc-500 dark:text-zinc-400">
            Dependency Graph Links ({localEdges.length})
          </h2>
          {localEdges.length === 0 ? (
            <p className="text-xs text-zinc-500">No dependency edges recorded for this incident.</p>
          ) : (
            <div className="space-y-1.5 max-h-72 overflow-y-auto text-xs font-mono">
              {localEdges.map((edge, idx) => (
                <div
                  key={idx}
                  className="px-2.5 py-1.5 rounded bg-zinc-50 dark:bg-zinc-950 border border-zinc-200 dark:border-zinc-800 flex items-center justify-between gap-2"
                >
                  <span className="truncate">{edge.from}</span>
                  <span className="text-sky-600 dark:text-sky-400 shrink-0">--{edge.relation}--&gt;</span>
                  <span className="truncate">{edge.to}</span>
                </div>
              ))}
            </div>
          )}
        </div>
      </div>

      {/* Related Findings & Logs */}
      <div className="rounded border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/70 p-4 space-y-3">
        <h2 className="text-xs font-mono uppercase tracking-wider text-zinc-500 dark:text-zinc-400">
          Related Findings ({relatedFindings.length})
        </h2>
        <div className="space-y-3">
          {relatedFindings.map((f) => (
            <div
              key={f.id}
              className="rounded border border-zinc-200 dark:border-zinc-800 p-3 space-y-2"
            >
              <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
                <div className="font-mono font-medium">
                  {f.resourceKind}/{f.resourceName} ({f.namespace ?? 'cluster'})
                </div>
                <div className="text-[11px] font-mono text-zinc-500">
                  Occurrences: {f.occurrences ?? 1} · Status: {f.status ?? 'Active'}
                </div>
              </div>
              <div className="text-xs text-zinc-700 dark:text-zinc-300">{f.symptom}</div>
              {f.logSnippet && (
                <pre className="p-2.5 rounded bg-zinc-950 text-zinc-200 text-[11px] font-mono overflow-x-auto max-h-48">
                  {f.logSnippet}
                </pre>
              )}
            </div>
          ))}
        </div>
      </div>

      {/* Raw JSON Details */}
      <details className="rounded border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/70 p-4">
        <summary className="text-xs font-mono cursor-pointer text-zinc-600 dark:text-zinc-300">
          Raw Incident Payload (JSON)
        </summary>
        <pre className="mt-3 p-3 rounded bg-zinc-950 text-zinc-200 text-[11px] font-mono overflow-x-auto max-h-80">
          {JSON.stringify(incident, null, 2)}
        </pre>
      </details>
    </div>
  )
}
