export type ErrorSeverity = 'Critical' | 'Warning'

export type ErrorComponent =
  | 'ControlPlane'
  | 'Node'
  | 'Workload'
  | 'Pod'
  | 'Network'
  | 'Storage'
  | 'Logs'

export interface ErrorEvent {
  eventType?: string
  reason: string
  message: string
  count?: number
  lastSeen?: string
}

export interface ErrorRecord {
  id: string
  severity: ErrorSeverity
  component: ErrorComponent
  namespace?: string
  resourceKind: string
  resourceName: string
  timestamp: string
  symptom: string
  events: ErrorEvent[]
  logSnippet?: string
  suggestedCommands: string[]
}

export interface ResourceHealthCount {
  healthy: number
  unhealthy: number
}

export interface ErrorSummaryCount {
  critical: number
  warning: number
  total: number
}

export interface SystemMonitorStatus {
  nodes: ResourceHealthCount
  pods: ResourceHealthCount
  services: ResourceHealthCount
  pvcs: ResourceHealthCount
  activeErrors: ErrorSummaryCount
  lastUpdated?: string
}

export interface NodeSummary {
  name: string
  ready: boolean
  conditions: string[]
  cpuCapacity: string
  memoryCapacity: string
  cpuAllocatable: string
  memoryAllocatable: string
  cpuUsage?: string
  memoryUsage?: string
}

export interface PodSummary {
  namespace: string
  name: string
  phase: string
  ready: string
  restarts: number
  nodeName?: string
  issue?: string
  containers?: string[]
}

export interface ServiceSummary {
  namespace: string
  name: string
  serviceType: string
  clusterIp: string
  readyEndpoints: number
  healthy: boolean
}

export interface IngressSummary {
  namespace: string
  name: string
  hosts: string[]
  healthy: boolean
  issue?: string
}

export interface PvcSummary {
  namespace: string
  name: string
  phase: string
  storageClass?: string
  capacity?: string
  healthy: boolean
}

export interface WorkloadSummary {
  kind: string
  namespace: string
  name: string
  desired: number
  ready: number
  healthy: boolean
  issue?: string
}

export interface ActiveMonitorInfo {
  name: string
  namespace: string
  namespaces: string[]
  scanIntervalSeconds: number
  isLeader: boolean
}

export interface MonitorSnapshot {
  status: SystemMonitorStatus
  errors: ErrorRecord[]
  nodes: NodeSummary[]
  pods: PodSummary[]
  workloads?: WorkloadSummary[]
  services: ServiceSummary[]
  ingresses: IngressSummary[]
  pvcs: PvcSummary[]
  activeMonitor?: ActiveMonitorInfo
}

export interface ClusterInfo {
  mode: string
  gitVersion: string
  platform: string
  defaultNamespace: string
}

export interface HealthResponse {
  status: string
  version: string
  k8sConnected: boolean
  cluster?: ClusterInfo
  error?: string
}
