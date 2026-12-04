import {
  Activity,
  AlertTriangle,
  Box,
  Cpu,
  FileWarning,
  HardDrive,
  Network,
  Server,
  ShieldAlert,
} from 'lucide-react'
import type { ErrorComponent, MonitorSnapshot } from '../types'

interface OverviewViewProps {
  snapshot: MonitorSnapshot
  onSelectComponentFilter: (component: ErrorComponent | 'all') => void
}

export function OverviewView({ snapshot, onSelectComponentFilter }: OverviewViewProps) {
  const { status, errors, ingresses } = snapshot

  const controlPlaneErrors = errors.filter((e) => e.component === 'ControlPlane').length
  const podErrors = errors.filter((e) => e.component === 'Pod').length
  const workloadErrors = errors.filter((e) => e.component === 'Workload').length
  const logErrors = errors.filter((e) => e.component === 'Logs').length
  const healthyIngresses = ingresses.filter((i) => i.healthy).length
  const unhealthyIngresses = ingresses.filter((i) => !i.healthy).length

  const cards: Array<{
    title: string
    component: ErrorComponent | 'all'
    icon: typeof Server
    healthy: number | string
    unhealthy: number
    subtitle: string
  }> = [
    {
      title: 'Control Plane',
      component: 'ControlPlane',
      icon: Activity,
      healthy: controlPlaneErrors === 0 ? 'Healthy' : 'Degraded',
      unhealthy: controlPlaneErrors,
      subtitle: 'apiserver, etcd, scheduler, coredns',
    },
    {
      title: 'Nodes',
      component: 'Node',
      icon: Server,
      healthy: status.nodes.healthy,
      unhealthy: status.nodes.unhealthy,
      subtitle: 'Ready & pressure conditions',
    },
    {
      title: 'Pods',
      component: 'Pod',
      icon: Box,
      healthy: status.pods.healthy,
      unhealthy: podErrors,
      subtitle: 'CrashLoop, OOMKilled, Pending, Probes',
    },
    {
      title: 'Workloads',
      component: 'Workload',
      icon: Cpu,
      healthy: workloadErrors === 0 ? 'Synced' : 'Degraded',
      unhealthy: workloadErrors,
      subtitle: 'Deployments, StatefulSets, DaemonSets, Jobs',
    },
    {
      title: 'Services & Ingress',
      component: 'Network',
      icon: Network,
      healthy: status.services.healthy + healthyIngresses,
      unhealthy: status.services.unhealthy + unhealthyIngresses,
      subtitle: `${ingresses.length} ingresses, 0-endpoint & backend checks`,
    },
    {
      title: 'PVCs (Storage)',
      component: 'Storage',
      icon: HardDrive,
      healthy: status.pvcs.healthy,
      unhealthy: status.pvcs.unhealthy,
      subtitle: 'Bound vs Pending / Lost',
    },
    {
      title: 'App Logs',
      component: 'Logs',
      icon: FileWarning,
      healthy: logErrors === 0 ? 'Clean' : 'Matches',
      unhealthy: logErrors,
      subtitle: 'Regex pattern matches in Running pods',
    },
  ]

  return (
    <div className="space-y-6">
      <div className="grid grid-cols-1 md:grid-cols-3 gap-4">
        <div className="border border-zinc-800 bg-zinc-900/70 rounded-lg p-4 flex items-center justify-between">
          <div>
            <p className="text-xs uppercase tracking-wider text-zinc-400">Critical Errors</p>
            <p className="font-mono text-3xl font-semibold text-red-400 mt-1">
              {status.activeErrors.critical}
            </p>
          </div>
          <ShieldAlert className="w-8 h-8 text-red-400/70" />
        </div>

        <div className="border border-zinc-800 bg-zinc-900/70 rounded-lg p-4 flex items-center justify-between">
          <div>
            <p className="text-xs uppercase tracking-wider text-zinc-400">Warnings</p>
            <p className="font-mono text-3xl font-semibold text-amber-400 mt-1">
              {status.activeErrors.warning}
            </p>
          </div>
          <AlertTriangle className="w-8 h-8 text-amber-400/70" />
        </div>

        <div className="border border-zinc-800 bg-zinc-900/70 rounded-lg p-4 flex flex-col justify-between">
          <p className="text-xs uppercase tracking-wider text-zinc-400">Last Reconciliation</p>
          <p className="font-mono text-sm text-zinc-200 mt-2 break-all">
            {status.lastUpdated ?? 'Waiting for initial scan...'}
          </p>
        </div>
      </div>

      <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-4">
        {cards.map((card) => {
          const Icon = card.icon
          const hasIssues = card.unhealthy > 0
          return (
            <button
              key={card.title}
              type="button"
              onClick={() => onSelectComponentFilter(card.component)}
              className="text-left border border-zinc-800 hover:border-zinc-600 bg-zinc-900/60 hover:bg-zinc-900 rounded-lg p-4 transition-colors"
            >
              <div className="flex items-center justify-between mb-3">
                <div className="flex items-center gap-2">
                  <Icon className="w-4 h-4 text-slate-400" />
                  <h3 className="text-sm font-medium text-zinc-100">{card.title}</h3>
                </div>
                <span
                  className={`font-mono text-xs px-2 py-0.5 rounded border ${
                    hasIssues
                      ? 'border-red-500/40 bg-red-500/10 text-red-300'
                      : 'border-emerald-500/30 bg-emerald-500/10 text-emerald-300'
                  }`}
                >
                  {hasIssues ? `${card.unhealthy} issue(s)` : 'OK'}
                </span>
              </div>

              <div className="flex items-baseline gap-4 font-mono text-xs text-zinc-300">
                <span>
                  Healthy:{' '}
                  <strong className="text-emerald-400 text-sm">{card.healthy}</strong>
                </span>
                <span>
                  Unhealthy:{' '}
                  <strong className={hasIssues ? 'text-red-400 text-sm' : 'text-zinc-400 text-sm'}>
                    {card.unhealthy}
                  </strong>
                </span>
              </div>
              <p className="text-xs text-zinc-500 mt-2">{card.subtitle}</p>
            </button>
          )
        })}
      </div>
    </div>
  )
}
