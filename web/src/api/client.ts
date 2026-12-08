import { z } from 'zod'
import {
  ErrorEventSchema,
  HealthResponseSchema,
  IncidentRecordSchema,
  IncidentSilenceSchema,
  MonitorSnapshotSchema,
  NotificationTestResponseSchema,
  PodLogsResponseSchema,
  PoliciesResponseSchema,
  RemediationRecordSchema,
  ResourceYamlResponseSchema,
} from '../schemas/api'
import type {
  HealthResponse,
  IncidentRecord,
  IncidentSilence,
  MonitorSnapshot,
  NotificationTestResponse,
  PodLogsResponse,
  PoliciesResponse,
  RemediationAction,
  RemediationRecord,
  ResourceYamlResponse,
  ErrorEvent,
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
