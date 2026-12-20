import type { z } from 'zod'
import type {
  ActiveMonitorInfoSchema,
  ApplyResourceResultSchema,
  ApprovalStatusSchema,
  AutoRemediationPolicySchema,
  BlastRadiusItemSchema,
  BlastRadiusReportSchema,
  ClusterInfoSchema,
  DrainNodeResponseSchema,
  ErrorComponentSchema,
  ErrorEventSchema,
  ErrorRecordSchema,
  ErrorSeveritySchema,
  FindingStatusSchema,
  HealthResponseSchema,
  HygieneCategorySchema,
  HygieneFindingSchema,
  HygieneFixResponseSchema,
  HygienePruneResponseSchema,
  IncidentPhaseSchema,
  IncidentRecordSchema,
  IncidentSilenceSchema,
  IngressSummarySchema,
  KindCollectionStatusSchema,
  MetricSamplePointSchema,
  MetricsHistorySnapshotSchema,
  MonitorSnapshotSchema,
  MutationAuditEntrySchema,
  MutationPolicySchema,
  NodeSummarySchema,
  NodeTaintSummarySchema,
  NotificationTestResponseSchema,
  PodLogsResponseSchema,
  PodSummarySchema,
  PoliciesResponseSchema,
  PvcSummarySchema,
  RemediationActionSchema,
  RemediationPhaseSchema,
  RemediationPolicySchema,
  RemediationRecordSchema,
  ResourceRefSchema,
  ResourceYamlResponseSchema,
  RootCauseCandidateSchema,
  ServiceSummarySchema,
  SystemMonitorStatusSchema,
  TimelineEventSchema,
  TopologyEdgeSchema,
  TopologyGraphSchema,
  TopologyNodeSchema,
  WorkloadRevisionSummarySchema,
  WorkloadSummarySchema,
} from '../schemas/api'

export type ErrorSeverity = z.infer<typeof ErrorSeveritySchema>
export type HygieneCategory = z.infer<typeof HygieneCategorySchema>
export type HygieneFinding = z.infer<typeof HygieneFindingSchema>
export type ErrorComponent = z.infer<typeof ErrorComponentSchema>
export type FindingStatus = z.infer<typeof FindingStatusSchema>
export type ErrorEvent = z.infer<typeof ErrorEventSchema>
export type ResourceRef = z.infer<typeof ResourceRefSchema>
export type ErrorRecord = z.infer<typeof ErrorRecordSchema>
export type RootCauseCandidate = z.infer<typeof RootCauseCandidateSchema>
export type TimelineEvent = z.infer<typeof TimelineEventSchema>
export type IncidentPhase = z.infer<typeof IncidentPhaseSchema>
export type IncidentRecord = z.infer<typeof IncidentRecordSchema>
export type IncidentSilence = z.infer<typeof IncidentSilenceSchema>
export type ResourceYamlResponse = z.infer<typeof ResourceYamlResponseSchema>
export type NotificationTestResponse = z.infer<typeof NotificationTestResponseSchema>
export type TopologyNode = z.infer<typeof TopologyNodeSchema>
export type TopologyEdge = z.infer<typeof TopologyEdgeSchema>
export type TopologyGraph = z.infer<typeof TopologyGraphSchema>
export type SystemMonitorStatus = z.infer<typeof SystemMonitorStatusSchema>
export type NodeSummary = z.infer<typeof NodeSummarySchema>
export type PodSummary = z.infer<typeof PodSummarySchema>
export type WorkloadSummary = z.infer<typeof WorkloadSummarySchema>
export type ServiceSummary = z.infer<typeof ServiceSummarySchema>
export type IngressSummary = z.infer<typeof IngressSummarySchema>
export type PvcSummary = z.infer<typeof PvcSummarySchema>
export type ActiveMonitorInfo = z.infer<typeof ActiveMonitorInfoSchema>
export type KindCollectionStatus = z.infer<typeof KindCollectionStatusSchema>
export type MonitorSnapshot = z.infer<typeof MonitorSnapshotSchema>
export type ClusterInfo = z.infer<typeof ClusterInfoSchema>
export type HealthResponse = z.infer<typeof HealthResponseSchema>
export type PodLogsResponse = z.infer<typeof PodLogsResponseSchema>
export type RemediationAction = z.infer<typeof RemediationActionSchema>
export type ApprovalStatus = z.infer<typeof ApprovalStatusSchema>
export type RemediationPhase = z.infer<typeof RemediationPhaseSchema>
export type RemediationPolicy = z.infer<typeof RemediationPolicySchema>
export type RemediationRecord = z.infer<typeof RemediationRecordSchema>
export type PoliciesResponse = z.infer<typeof PoliciesResponseSchema>
export type NodeTaintSummary = z.infer<typeof NodeTaintSummarySchema>
export type MutationPolicy = z.infer<typeof MutationPolicySchema>
export type AutoRemediationPolicy = z.infer<typeof AutoRemediationPolicySchema>
export type MutationAuditEntry = z.infer<typeof MutationAuditEntrySchema>
export type ApplyResourceResult = z.infer<typeof ApplyResourceResultSchema>
export type BlastRadiusItem = z.infer<typeof BlastRadiusItemSchema>
export type BlastRadiusReport = z.infer<typeof BlastRadiusReportSchema>
export type MetricSamplePoint = z.infer<typeof MetricSamplePointSchema>
export type MetricsHistorySnapshot = z.infer<typeof MetricsHistorySnapshotSchema>
export type WorkloadRevisionSummary = z.infer<typeof WorkloadRevisionSummarySchema>
export type DrainNodeResponse = z.infer<typeof DrainNodeResponseSchema>
export type HygieneFixResponse = z.infer<typeof HygieneFixResponseSchema>
export type HygienePruneResponse = z.infer<typeof HygienePruneResponseSchema>
