import { z } from 'zod'

export const ErrorSeveritySchema = z.enum(['Critical', 'Warning'])

export const ErrorComponentSchema = z.enum([
  'ControlPlane',
  'Node',
  'Workload',
  'Pod',
  'Network',
  'Storage',
  'Logs',
])

export const FindingStatusSchema = z.enum(['Active', 'Resolved', 'Suppressed'])

export const ErrorEventSchema = z.object({
  eventType: z.string().optional(),
  reason: z.string(),
  message: z.string(),
  count: z.number().optional(),
  lastSeen: z.string().optional(),
})

export const EvidenceRefSchema = z.object({
  kind: z.string(),
  summary: z.string(),
  timestamp: z.string().optional(),
})

export const ResourceRefSchema = z.object({
  kind: z.string(),
  namespace: z.string().optional(),
  name: z.string(),
  role: z.string().optional(),
})

export const ErrorRecordSchema = z.object({
  id: z.string(),
  severity: ErrorSeveritySchema,
  component: ErrorComponentSchema,
  namespace: z.string().optional(),
  resourceKind: z.string(),
  resourceName: z.string(),
  timestamp: z.string(),
  symptom: z.string(),
  events: z.array(ErrorEventSchema).default([]),
  logSnippet: z.string().optional(),
  suggestedCommands: z.array(z.string()).default([]),
  fingerprint: z.string().optional(),
  firstSeen: z.string().optional(),
  lastSeen: z.string().optional(),
  occurrences: z.number().optional(),
  resolvedAt: z.string().optional(),
  status: FindingStatusSchema.optional(),
  confidence: z.number().optional(),
  impact: z.string().optional(),
  evidenceRefs: z.array(EvidenceRefSchema).default([]),
  relatedResources: z.array(ResourceRefSchema).default([]),
  recommendedActions: z.array(z.string()).default([]),
  runbookUrl: z.string().optional(),
})

export const RootCauseCandidateSchema = z.object({
  ruleId: z.string(),
  summary: z.string(),
  explanation: z.string(),
  confidence: z.number(),
  evidence: z.array(z.string()).default([]),
})

export const TimelineEventSchema = z.object({
  timestamp: z.string(),
  kind: z.string(),
  source: z.string(),
  resource: z.string(),
  namespace: z.string().optional(),
  title: z.string(),
  detail: z.string(),
  severity: ErrorSeveritySchema,
})

export const IncidentPhaseSchema = z.enum(['Open', 'Investigating', 'Mitigated', 'Resolved'])

export const IncidentRecordSchema = z.object({
  id: z.string(),
  title: z.string(),
  severity: ErrorSeveritySchema,
  namespace: z.string().optional(),
  phase: IncidentPhaseSchema,
  rootCauseCandidates: z.array(RootCauseCandidateSchema).default([]),
  confidence: z.number(),
  findingRefs: z.array(z.string()).default([]),
  relatedResources: z.array(ResourceRefSchema).default([]),
  timelineStart: z.string(),
  timelineEnd: z.string(),
  evidenceCount: z.number(),
  recommendedActions: z.array(z.string()).default([]),
  suggestedChecks: z.array(z.string()).default([]),
  alternativeHypotheses: z.array(z.string()).default([]),
  timeline: z.array(TimelineEventSchema).default([]),
  fingerprint: z.string(),
  silenced: z.boolean().default(false),
  silencedUntil: z.string().optional(),
})

export const IncidentSilenceSchema = z.object({
  fingerprint: z.string(),
  incidentTitle: z.string().optional(),
  silencedUntil: z.string().optional(),
  reason: z.string().optional(),
  createdAt: z.string(),
})

export const ResourceYamlResponseSchema = z.object({
  kind: z.string(),
  namespace: z.string().nullable().optional(),
  name: z.string(),
  yaml: z.string(),
})

export const NotificationTestResponseSchema = z.object({
  ok: z.boolean().optional(),
  error: z.string().optional(),
  results: z
    .array(
      z.object({
        channel: z.string(),
        ok: z.boolean(),
        detail: z.string(),
      }),
    )
    .default([]),
})

export const TopologyNodeSchema = z.object({
  id: z.string(),
  kind: z.string(),
  namespace: z.string().optional(),
  name: z.string(),
  healthy: z.boolean(),
  statusLabel: z.string().optional(),
})

export const TopologyEdgeSchema = z.object({
  from: z.string(),
  to: z.string(),
  relation: z.string(),
})

export const TopologyGraphSchema = z.object({
  nodes: z.array(TopologyNodeSchema).default([]),
  edges: z.array(TopologyEdgeSchema).default([]),
})

export const ResourceHealthCountSchema = z.object({
  healthy: z.number(),
  unhealthy: z.number(),
})

export const ErrorSummaryCountSchema = z.object({
  critical: z.number(),
  warning: z.number(),
  total: z.number(),
})

export const SystemMonitorStatusSchema = z.object({
  nodes: ResourceHealthCountSchema,
  pods: ResourceHealthCountSchema,
  services: ResourceHealthCountSchema,
  pvcs: ResourceHealthCountSchema,
  activeErrors: ErrorSummaryCountSchema,
  activeIncidents: z.number().optional(),
  staleSnapshot: z.boolean().optional(),
  lastUpdated: z.string().optional(),
})

export const NodeTaintSummarySchema = z.object({
  key: z.string(),
  value: z.string().optional(),
  effect: z.string(),
})

export const NodeSummarySchema = z.object({
  name: z.string(),
  ready: z.boolean(),
  conditions: z.array(z.string()).default([]),
  cpuCapacity: z.string(),
  memoryCapacity: z.string(),
  cpuAllocatable: z.string(),
  memoryAllocatable: z.string(),
  cpuUsage: z.string().optional(),
  memoryUsage: z.string().optional(),
  unschedulable: z.boolean().default(false),
  labels: z.record(z.string(), z.string()).default({}),
  taints: z.array(NodeTaintSummarySchema).default([]),
})

export const PodSummarySchema = z.object({
  namespace: z.string(),
  name: z.string(),
  phase: z.string(),
  ready: z.string(),
  restarts: z.number(),
  nodeName: z.string().optional(),
  issue: z.string().optional(),
  containers: z.array(z.string()).default([]),
  initContainers: z.array(z.string()).default([]),
  ownerKind: z.string().optional(),
  ownerName: z.string().optional(),
  pvcRefs: z.array(z.string()).default([]),
  configMapRefs: z.array(z.string()).default([]),
  secretRefs: z.array(z.string()).default([]),
  cpuUsage: z.string().optional(),
  memoryUsage: z.string().optional(),
})

export const WorkloadSummarySchema = z.object({
  kind: z.string(),
  namespace: z.string(),
  name: z.string(),
  desired: z.number(),
  ready: z.number(),
  healthy: z.boolean(),
  issue: z.string().optional(),
})

export const ServiceSummarySchema = z.object({
  namespace: z.string(),
  name: z.string(),
  serviceType: z.string(),
  clusterIp: z.string(),
  readyEndpoints: z.number(),
  healthy: z.boolean(),
  targetPods: z.array(z.string()).default([]),
})

export const IngressSummarySchema = z.object({
  namespace: z.string(),
  name: z.string(),
  hosts: z.array(z.string()).default([]),
  healthy: z.boolean(),
  issue: z.string().optional(),
  backendServices: z.array(z.string()).default([]),
  probeStatus: z.number().optional(),
  probeLatencyMs: z.number().optional(),
  probeOk: z.boolean().optional(),
})

export const PvcSummarySchema = z.object({
  namespace: z.string(),
  name: z.string(),
  phase: z.string(),
  storageClass: z.string().optional(),
  capacity: z.string().optional(),
  healthy: z.boolean(),
})

export const ActiveMonitorInfoSchema = z.object({
  name: z.string(),
  namespace: z.string(),
  namespaces: z.array(z.string()).default([]),
  scanIntervalSeconds: z.number(),
  isLeader: z.boolean(),
})

export const KindCollectionStatusSchema = z.object({
  kind: z.string(),
  ok: z.boolean(),
  count: z.number(),
  error: z.string().optional(),
})

export const HygieneCategorySchema = z.enum(['Orphaned', 'BestPractice', 'Security'])

export const HygieneFindingSchema = z.object({
  id: z.string(),
  category: HygieneCategorySchema,
  severity: ErrorSeveritySchema,
  resourceKind: z.string(),
  namespace: z.string().optional(),
  resourceName: z.string(),
  issue: z.string(),
  recommendation: z.string(),
  suggestedCommand: z.string().optional(),
})

export const NotificationChannelSummarySchema = z.object({
  telegram: z.boolean().default(false),
  discord: z.boolean().default(false),
  slack: z.boolean().default(false),
  webhook: z.boolean().default(false),
  cooldownSeconds: z.number().default(900),
})

export const MonitorSnapshotSchema = z.object({
  status: SystemMonitorStatusSchema,
  errors: z.array(ErrorRecordSchema).default([]),
  incidents: z.array(IncidentRecordSchema).default([]),
  topology: TopologyGraphSchema.default({ nodes: [], edges: [] }),
  timeline: z.array(TimelineEventSchema).default([]),
  nodes: z.array(NodeSummarySchema).default([]),
  pods: z.array(PodSummarySchema).default([]),
  workloads: z.array(WorkloadSummarySchema).default([]),
  services: z.array(ServiceSummarySchema).default([]),
  ingresses: z.array(IngressSummarySchema).default([]),
  pvcs: z.array(PvcSummarySchema).default([]),
  hygiene: z.array(HygieneFindingSchema).default([]),
  healthScore: z.number().default(100),
  activeMonitor: ActiveMonitorInfoSchema.optional(),
  collectionHealth: z.array(KindCollectionStatusSchema).default([]),
  stale: z.boolean().default(false),
  metricsAvailable: z.boolean().default(false),
})

export const ClusterInfoSchema = z.object({
  mode: z.string(),
  gitVersion: z.string(),
  platform: z.string(),
  defaultNamespace: z.string(),
})

export const HealthResponseSchema = z.object({
  status: z.string(),
  version: z.string(),
  k8sConnected: z.boolean(),
  cluster: ClusterInfoSchema.optional(),
  error: z.string().optional(),
})

export const PodLogsResponseSchema = z.object({
  namespace: z.string(),
  pod: z.string(),
  previous: z.boolean(),
  totalLines: z.number(),
  truncated: z.boolean(),
  logs: z.string(),
})

export const RemediationActionSchema = z.enum([
  'RestartRollout',
  'DeleteFailedPod',
  'ScaleWorkload',
  'RerunCollection',
  'RefreshLogs',
])

export const ApprovalStatusSchema = z.enum(['Pending', 'Approved', 'Rejected'])

export const RemediationPhaseSchema = z.enum([
  'PendingApproval',
  'Disabled',
  'Approved',
  'Executing',
  'Succeeded',
  'Failed',
  'Rejected',
])

export const RemediationPolicySchema = z.object({
  enabled: z.boolean(),
  requireApproval: z.boolean(),
  allowedActions: z.array(RemediationActionSchema),
})

export const RemediationRecordSchema = z.object({
  id: z.string(),
  action: RemediationActionSchema,
  targetKind: z.string(),
  targetNamespace: z.string().optional(),
  targetName: z.string(),
  replicas: z.number().optional(),
  reason: z.string(),
  incidentRef: z.string().optional(),
  approvalStatus: ApprovalStatusSchema,
  phase: RemediationPhaseSchema,
  createdAt: z.string(),
  executedAt: z.string().optional(),
  message: z.string().optional(),
  auditLog: z.array(z.string()).default([]),
})

export const MutationPolicySchema = z.object({
  enabled: z.boolean(),
  tokenConfigured: z.boolean(),
  allowUnauthenticated: z.boolean(),
  effectiveEnabled: z.boolean(),
  protectedNamespaces: z.array(z.string()).default([]),
  execEnabled: z.boolean().default(false),
})

export const AutoRemediationPolicySchema = z.object({
  enabled: z.boolean(),
  killSwitch: z.boolean(),
  allowedNamespaces: z.array(z.string()).default([]),
  allowedRules: z.array(z.string()).default([]),
  cooldownSeconds: z.number(),
  maxActionsPerHour: z.number(),
})

export const MutationAuditEntrySchema = z.object({
  id: z.string(),
  timestamp: z.string(),
  action: z.string(),
  kind: z.string(),
  namespace: z.string().optional(),
  name: z.string(),
  dryRun: z.boolean(),
  status: z.string(),
  summary: z.string(),
  diffPreview: z.string().optional(),
})

export const ApplyResourceResultSchema = z.object({
  kind: z.string(),
  namespace: z.string().optional(),
  name: z.string(),
  action: z.string(),
  dryRun: z.boolean(),
  diff: z.string(),
  resourceVersion: z.string().optional(),
})

export const BlastRadiusItemSchema = z.object({
  id: z.string(),
  kind: z.string(),
  namespace: z.string().optional(),
  name: z.string(),
  relation: z.string(),
  direction: z.string(),
  depth: z.number(),
})

export const BlastRadiusReportSchema = z.object({
  targetId: z.string(),
  kind: z.string(),
  namespace: z.string().optional(),
  name: z.string(),
  impacted: z.array(BlastRadiusItemSchema).default([]),
  warnings: z.array(z.string()).default([]),
})

export const MetricSamplePointSchema = z.object({
  timestamp: z.string(),
  cpuMillicores: z.number(),
  memoryBytes: z.number(),
})

export const MetricsHistorySnapshotSchema = z.object({
  nodes: z.record(z.string(), z.array(MetricSamplePointSchema)).default({}),
  pods: z.record(z.string(), z.array(MetricSamplePointSchema)).default({}),
})

export const WorkloadRevisionSummarySchema = z.object({
  revision: z.number(),
  replicaSet: z.string(),
  createdAt: z.string().optional(),
  images: z.array(z.string()).default([]),
  replicas: z.number(),
  readyReplicas: z.number(),
  current: z.boolean(),
})

export const DrainNodeResponseSchema = z.object({
  node: z.string(),
  dryRun: z.boolean(),
  cordoned: z.boolean(),
  evicted: z.array(z.string()).default([]),
  skipped: z.array(z.string()).default([]),
  errors: z.array(z.string()).default([]),
})

export const HygieneFixResponseSchema = z.object({
  ok: z.boolean(),
  dryRun: z.boolean(),
  action: z.string(),
  summary: z.string(),
  diff: z.string().default(''),
})

export const HygienePruneResponseSchema = z.object({
  target: z.string(),
  dryRun: z.boolean(),
  matched: z.array(z.string()).default([]),
  deleted: z.array(z.string()).default([]),
  errors: z.array(z.string()).default([]),
})

export const PoliciesResponseSchema = z.object({
  remediation: RemediationPolicySchema,
  mutations: MutationPolicySchema.optional(),
  autoRemediation: AutoRemediationPolicySchema.optional(),
  activeMonitor: ActiveMonitorInfoSchema.optional(),
  notifications: NotificationChannelSummarySchema.optional(),
})
