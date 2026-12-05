import { z } from 'zod'
import {
  ErrorEventSchema,
  HealthResponseSchema,
  IncidentRecordSchema,
  MonitorSnapshotSchema,
  PodLogsResponseSchema,
  PoliciesResponseSchema,
  RemediationRecordSchema,
} from '../schemas/api'
import type {
  HealthResponse,
  IncidentRecord,
  MonitorSnapshot,
  PodLogsResponse,
  PoliciesResponse,
  RemediationAction,
  RemediationRecord,
  ErrorEvent,
} from '../types'

async function fetchJson<T>(url: string, schema: z.ZodType<T>, init?: RequestInit): Promise<T> {
  const res = await fetch(url, init)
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
  reason: string
  incidentRef?: string
}): Promise<RemediationRecord> {
  return fetchJson('/api/remediations', RemediationRecordSchema, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(payload),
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
