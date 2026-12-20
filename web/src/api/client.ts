import { z } from 'zod'
import {
  ApplyResourceResultSchema,
  AutoRemediationPolicySchema,
  BlastRadiusReportSchema,
  DrainNodeResponseSchema,
  ErrorEventSchema,
  HealthResponseSchema,
  HygieneFixResponseSchema,
  HygienePruneResponseSchema,
  IncidentRecordSchema,
  IncidentSilenceSchema,
  MetricsHistorySnapshotSchema,
  MonitorSnapshotSchema,
  MutationAuditEntrySchema,
  NotificationTestResponseSchema,
  PodLogsResponseSchema,
  PoliciesResponseSchema,
  RemediationRecordSchema,
  ResourceYamlResponseSchema,
  WorkloadRevisionSummarySchema,
} from '../schemas/api'
import type {
  ApplyResourceResult,
  AutoRemediationPolicy,
  BlastRadiusReport,
  DrainNodeResponse,
  ErrorEvent,
  HealthResponse,
  HygieneFixResponse,
  HygienePruneResponse,
  IncidentRecord,
  IncidentSilence,
  MetricsHistorySnapshot,
  MonitorSnapshot,
  MutationAuditEntry,
  NodeTaintSummary,
  NotificationTestResponse,
  PodLogsResponse,
  PoliciesResponse,
  RemediationAction,
  RemediationRecord,
  ResourceYamlResponse,
  WorkloadRevisionSummary,
} from '../types'

const TOKEN_STORAGE_KEY = 'kubeguard_token'

export function getApiToken(): string {
  try {
    return localStorage.getItem(TOKEN_STORAGE_KEY) ?? ''
  } catch {
    return ''
  }
}

export function setApiToken(token: string): void {
  try {
    const trimmed = token.trim()
    if (trimmed) {
      localStorage.setItem(TOKEN_STORAGE_KEY, trimmed)
    } else {
      localStorage.removeItem(TOKEN_STORAGE_KEY)
    }
  } catch {
    // ignore storage errors
  }
}

export function withAuthUrl(url: string): string {
  const tok = getApiToken()
  if (!tok) return url
  const sep = url.includes('?') ? '&' : '?'
  return `${url}${sep}token=${encodeURIComponent(tok)}`
}

async function fetchJson<T>(url: string, schema: z.ZodType<T>, init?: RequestInit): Promise<T> {
  const headers = new Headers(init?.headers)
  const tok = getApiToken()
  if (tok && !headers.has('Authorization')) {
    headers.set('Authorization', `Bearer ${tok}`)
  }
  const res = await fetch(url, { ...init, headers })
  if (!res.ok) {
    let detail = `HTTP ${res.status}`
    try {
      const errBody = (await res.json()) as { error?: string }
      if (errBody.error) {
        detail = errBody.error
      }
    } catch {
      // ignore non-json error body
    }
    throw new Error(detail)
  }
  const data: unknown = await res.json()
  return schema.parse(data)
}

export function fetchHealth(): Promise<HealthResponse> {
  return fetchJson('/healthz', HealthResponseSchema)
}

export function fetchResources(): Promise<MonitorSnapshot> {
  return fetchJson('/api/resources', MonitorSnapshotSchema)
}

export const AiExplainResponseSchema = z.object({
  provider: z.string(),
  model: z.string(),
  explanation: z.string(),
  redactedCount: z.number(),
})

export type AiExplainResponse = z.infer<typeof AiExplainResponseSchema>

export function explainIncident(id: string): Promise<AiExplainResponse> {
  return fetchJson(`/api/incidents/${encodeURIComponent(id)}/explain`, AiExplainResponseSchema, {
    method: 'POST',
  })
}

export function fetchIncidentDetail(id: string): Promise<IncidentRecord> {
  return fetchJson(`/api/incidents/${encodeURIComponent(id)}`, IncidentRecordSchema)
}

export function fetchPodLogs(
  namespace: string,
  pod: string,
  options: { container?: string; previous?: boolean; tail?: number },
): Promise<PodLogsResponse> {
  const params = new URLSearchParams()
  if (options.container) params.set('container', options.container)
  if (options.previous) params.set('previous', 'true')
  if (options.tail) params.set('tail', String(options.tail))
  return fetchJson(
    `/api/pods/${encodeURIComponent(namespace)}/${encodeURIComponent(pod)}/logs?${params.toString()}`,
    PodLogsResponseSchema,
  )
}

export function fetchResourceEvents(params: {
  kind?: string
  namespace?: string
  name?: string
}): Promise<ErrorEvent[]> {
  const q = new URLSearchParams()
  if (params.kind) q.set('kind', params.kind)
  if (params.namespace) q.set('namespace', params.namespace)
  if (params.name) q.set('name', params.name)
  return fetchJson(`/api/events?${q.toString()}`, z.array(ErrorEventSchema))
}

export function fetchPolicies(): Promise<PoliciesResponse> {
  return fetchJson('/api/policies', PoliciesResponseSchema)
}

export function fetchRemediations(): Promise<RemediationRecord[]> {
  return fetchJson('/api/remediations', z.array(RemediationRecordSchema))
}

export function requestRemediation(payload: {
  action: RemediationAction
  targetKind: string
  targetNamespace?: string
  targetName: string
  replicas?: number
  reason: string
  incidentRef?: string
}): Promise<RemediationRecord> {
  return fetchJson('/api/remediations', RemediationRecordSchema, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(payload),
  })
}

export function fetchResourceYaml(params: {
  kind: string
  namespace?: string
  name: string
}): Promise<ResourceYamlResponse> {
  const q = new URLSearchParams()
  q.set('kind', params.kind)
  if (params.namespace) q.set('namespace', params.namespace)
  q.set('name', params.name)
  return fetchJson(`/api/resource/yaml?${q.toString()}`, ResourceYamlResponseSchema)
}

export function fetchSilences(): Promise<IncidentSilence[]> {
  return fetchJson('/api/silences', z.array(IncidentSilenceSchema))
}

export function silenceIncident(
  id: string,
  payload: { durationSeconds?: number; reason?: string },
): Promise<IncidentSilence> {
  return fetchJson(`/api/incidents/${encodeURIComponent(id)}/silence`, IncidentSilenceSchema, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(payload),
  })
}

export function unsilenceIncident(id: string): Promise<{ unsilenced: boolean; fingerprint: string }> {
  return fetchJson(
    `/api/incidents/${encodeURIComponent(id)}/silence`,
    z.object({ unsilenced: z.boolean(), fingerprint: z.string() }),
    { method: 'DELETE' },
  )
}

export function testNotifications(): Promise<NotificationTestResponse> {
  return fetchJson('/api/notifications/test', NotificationTestResponseSchema, {
    method: 'POST',
  })
}

export function approveRemediation(
  id: string,
  approve: boolean,
  approvedBy: string,
): Promise<RemediationRecord> {
  return fetchJson(`/api/remediations/${encodeURIComponent(id)}/approve`, RemediationRecordSchema, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ approve, approvedBy }),
  })
}

export function applyResourceYaml(payload: {
  yaml: string
  namespace?: string
  dryRun: boolean
  forceProtected?: boolean
}): Promise<{ results: ApplyResourceResult[] }> {
  return fetchJson(
    '/api/resources/apply',
    z.object({ results: z.array(ApplyResourceResultSchema) }),
    {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(payload),
    },
  )
}

export function replaceResourceYaml(payload: {
  kind: string
  namespace?: string
  name: string
  yaml: string
  resourceVersion?: string
  dryRun: boolean
  forceProtected?: boolean
}): Promise<ApplyResourceResult> {
  return fetchJson('/api/resources/yaml', ApplyResourceResultSchema, {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(payload),
  })
}

export function deleteClusterResource(payload: {
  kind: string
  namespace?: string
  name: string
  confirmName: string
  gracePeriodSeconds?: number
}): Promise<{ ok: boolean; message: string }> {
  return fetchJson(
    '/api/resources',
    z.object({ ok: z.boolean(), message: z.string() }),
    {
      method: 'DELETE',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(payload),
    },
  )
}

export type QuickPatchPayload =
  | { op: 'scale'; replicas: number }
  | { op: 'updateImage'; container: string; image: string }
  | {
      op: 'updateResources'
      container: string
      cpu_request?: string
      cpu_limit?: string
      memory_request?: string
      memory_limit?: string
    }
  | { op: 'updateConfigMap'; data: Record<string, string> }
  | { op: 'restartRollout' }

export function quickPatchResource(payload: {
  kind: string
  namespace?: string
  name: string
  patch: QuickPatchPayload
  dryRun: boolean
  forceProtected?: boolean
}): Promise<ApplyResourceResult> {
  return fetchJson('/api/resources/quick', ApplyResourceResultSchema, {
    method: 'PATCH',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(payload),
  })
}

export function fetchBlastRadius(params: {
  kind: string
  namespace?: string
  name: string
}): Promise<BlastRadiusReport> {
  const q = new URLSearchParams()
  q.set('kind', params.kind)
  if (params.namespace) q.set('namespace', params.namespace)
  q.set('name', params.name)
  return fetchJson(`/api/resources/blast-radius?${q.toString()}`, BlastRadiusReportSchema)
}

export function fetchMutationAudit(): Promise<MutationAuditEntry[]> {
  return fetchJson('/api/audit', z.array(MutationAuditEntrySchema))
}

export function fetchMetricsHistory(): Promise<MetricsHistorySnapshot> {
  return fetchJson('/api/metrics/history', MetricsHistorySnapshotSchema)
}

export function buildExecWsUrl(params: {
  namespace: string
  pod: string
  container?: string
  shell?: string
}): string {
  const proto = window.location.protocol === 'https:' ? 'wss:' : 'ws:'
  const q = new URLSearchParams()
  if (params.container) q.set('container', params.container)
  if (params.shell) q.set('shell', params.shell)
  const tok = getApiToken()
  if (tok) q.set('token', tok)
  return `${proto}//${window.location.host}/api/pods/${encodeURIComponent(params.namespace)}/${encodeURIComponent(params.pod)}/exec?${q.toString()}`
}

export function cordonNode(name: string, unschedulable: boolean): Promise<{ ok: boolean; node: string; unschedulable: boolean }> {
  const action = unschedulable ? 'cordon' : 'uncordon'
  return fetchJson(
    `/api/nodes/${encodeURIComponent(name)}/${action}`,
    z.object({ ok: z.boolean(), node: z.string(), unschedulable: z.boolean() }),
    { method: 'POST' },
  )
}

export function drainNode(
  name: string,
  payload: { dryRun: boolean; gracePeriodSeconds?: number },
): Promise<DrainNodeResponse> {
  return fetchJson(`/api/nodes/${encodeURIComponent(name)}/drain`, DrainNodeResponseSchema, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(payload),
  })
}

export function patchNodeMetadata(
  name: string,
  payload: {
    labels?: Record<string, string | null>
    taints?: NodeTaintSummary[]
    dryRun: boolean
  },
): Promise<{ ok: boolean; node: string; dryRun: boolean; diff: string }> {
  return fetchJson(
    `/api/nodes/${encodeURIComponent(name)}/metadata`,
    z.object({ ok: z.boolean(), node: z.string(), dryRun: z.boolean(), diff: z.string() }),
    {
      method: 'PATCH',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(payload),
    },
  )
}

export function fetchDeploymentRevisions(
  namespace: string,
  name: string,
): Promise<WorkloadRevisionSummary[]> {
  return fetchJson(
    `/api/workloads/${encodeURIComponent(namespace)}/${encodeURIComponent(name)}/revisions`,
    z.array(WorkloadRevisionSummarySchema),
  )
}

export function rollbackDeployment(
  namespace: string,
  name: string,
  payload: { revision?: number; dryRun: boolean; forceProtected?: boolean },
): Promise<{
  ok: boolean
  namespace: string
  name: string
  targetRevision: number
  dryRun: boolean
  diff: string
}> {
  return fetchJson(
    `/api/workloads/${encodeURIComponent(namespace)}/${encodeURIComponent(name)}/rollback`,
    z.object({
      ok: z.boolean(),
      namespace: z.string(),
      name: z.string(),
      targetRevision: z.number(),
      dryRun: z.boolean(),
      diff: z.string(),
    }),
    {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(payload),
    },
  )
}

export function fixHygieneFinding(payload: {
  findingId: string
  dryRun: boolean
}): Promise<HygieneFixResponse> {
  return fetchJson('/api/hygiene/fix', HygieneFixResponseSchema, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(payload),
  })
}

export function pruneHygieneResources(payload: {
  target: 'evicted-pods' | 'completed-jobs'
  namespace?: string
  dryRun: boolean
}): Promise<HygienePruneResponse> {
  return fetchJson('/api/hygiene/prune', HygienePruneResponseSchema, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(payload),
  })
}

export function setKillSwitch(active: boolean): Promise<AutoRemediationPolicy> {
  return fetchJson('/api/policies/kill-switch', AutoRemediationPolicySchema, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ active }),
  })
}

export function updateAutoRemediationPolicy(payload: {
  enabled?: boolean
  allowedNamespaces?: string[]
  allowedRules?: string[]
  cooldownSeconds?: number
  maxActionsPerHour?: number
}): Promise<AutoRemediationPolicy> {
  return fetchJson('/api/policies/auto-remediation', AutoRemediationPolicySchema, {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(payload),
  })
}
