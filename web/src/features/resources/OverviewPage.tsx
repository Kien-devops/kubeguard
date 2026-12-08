import { useMemo } from 'react'
import { Link } from 'react-router-dom'
import { ArrowRight, GitBranch, Server } from 'lucide-react'
import { ErrorBanner, LoadingSkeleton } from '../../components/Skeleton'
import { StatusBadge } from '../../components/StatusBadge'
import { useNamespace } from '../../hooks/useNamespace'
import type { MonitorSnapshot } from '../../types'
import {
  calcPercent,
  formatBytesShort,
  parseCpuMillicores,
  parseMemoryBytes,
} from '../../utils/k8sUnits'

interface OverviewPageProps {
  snapshot: MonitorSnapshot
  loading: boolean
  error: Error | null
  onRetry: () => void
}

export function OverviewPage({ snapshot, loading, error, onRetry }: OverviewPageProps) {
  const { namespace } = useNamespace()
  const { status, incidents, errors } = snapshot

  const scopedIncidents = useMemo(
    () =>
      (namespace === 'all'
        ? incidents
        : incidents.filter((i) => i.namespace === namespace || !i.namespace)
      ).filter((i) => !i.silenced),
    [incidents, namespace],
  )

  const silencedCount = useMemo(
    () => incidents.filter((i) => i.silenced).length,
    [incidents],
  )

  const topPods = useMemo(() => {
    const scoped =
      namespace === 'all'
        ? snapshot.pods
        : snapshot.pods.filter((p) => p.namespace === namespace)
    return scoped
      .filter((p) => p.memoryUsage || p.cpuUsage)
      .map((p) => ({
        pod: p,
        memBytes: parseMemoryBytes(p.memoryUsage) ?? 0,
        cpuMilli: parseCpuMillicores(p.cpuUsage) ?? 0,
      }))
      .sort((a, b) => b.memBytes - a.memBytes || b.cpuMilli - a.cpuMilli)
      .slice(0, 6)
  }, [snapshot.pods, namespace])

  const namespaceMatrix = useMemo(() => {
    const map = new Map<
      string,
      { pods: number; unhealthyPods: number; workloads: number; services: number; incidents: number }
    >()
    const ensure = (ns: string) => {
      let entry = map.get(ns)
      if (!entry) {
        entry = { pods: 0, unhealthyPods: 0, workloads: 0, services: 0, incidents: 0 }
        map.set(ns, entry)
      }
      return entry
    }
    for (const p of snapshot.pods) {
      const e = ensure(p.namespace)
      e.pods += 1
      if (p.issue) e.unhealthyPods += 1
    }
    for (const w of snapshot.workloads) {
      ensure(w.namespace).workloads += 1
    }
    for (const s of snapshot.services) {
      ensure(s.namespace).services += 1
    }
    for (const inc of snapshot.incidents) {
      if (inc.namespace) ensure(inc.namespace).incidents += 1
    }
    return Array.from(map.entries())
      .filter(([ns]) => namespace === 'all' || ns === namespace)
      .sort((a, b) => b[1].incidents + b[1].unhealthyPods - (a[1].incidents + a[1].unhealthyPods) || a[0].localeCompare(b[0]))
  }, [snapshot, namespace])

  const scoreColor =
    snapshot.healthScore >= 85
      ? 'bg-emerald-500'
      : snapshot.healthScore >= 60
        ? 'bg-amber-500'
        : 'bg-red-500'

  const cards = [
    {
      label: 'Active Incidents',
      value: scopedIncidents.length,
      sub:
        silencedCount > 0
          ? `${silencedCount} silenced · ${errors.filter((e) => e.severity === 'Critical').length} crit`
          : `${errors.filter((e) => e.severity === 'Critical').length} critical findings`,
      to: '/incidents',
      healthy: scopedIncidents.length === 0,
    },
    {
      label: 'Nodes',
      value: `${status.nodes.healthy}/${status.nodes.healthy + status.nodes.unhealthy}`,
      sub: `${status.nodes.unhealthy} unhealthy`,
      to: '/nodes',
      healthy: status.nodes.unhealthy === 0,
    },
    {
      label: 'Pods',
      value: `${status.pods.healthy}/${status.pods.healthy + status.pods.unhealthy}`,
      sub: `${status.pods.unhealthy} unhealthy`,
      to: '/workloads',
      healthy: status.pods.unhealthy === 0,
    },
    {
      label: 'Services',
      value: `${status.services.healthy}/${status.services.healthy + status.services.unhealthy}`,
      sub: `${status.services.unhealthy} zero-endpoint`,
      to: '/network',
      healthy: status.services.unhealthy === 0,
    },
    {
      label: 'PVCs',
      value: `${status.pvcs.healthy}/${status.pvcs.healthy + status.pvcs.unhealthy}`,
      sub: `${status.pvcs.unhealthy} unbound`,
      to: '/storage',
      healthy: status.pvcs.unhealthy === 0,
    },
  ]

  return (
    <div className="space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-base font-semibold tracking-tight">Cluster Health Overview</h1>
          <p className="text-xs text-zinc-500 dark:text-zinc-400">
            Real-time Kubernetes health summary, node capacity, and namespace status.
          </p>
        </div>
        <Link
          to={namespace === 'all' ? '/topology' : `/topology?ns=${encodeURIComponent(namespace)}`}
          className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md bg-zinc-900 text-white dark:bg-zinc-100 dark:text-zinc-900 hover:opacity-90 text-xs font-mono"
        >
          <GitBranch className="w-3.5 h-3.5" /> Open Topology
        </Link>
      </div>

      {error && <ErrorBanner message={error.message} onRetry={onRetry} />}

      {loading ? (
        <LoadingSkeleton rows={4} />
      ) : (
        <>
          {/* Top KPI Strip: Health Score + 5 Resource Cards */}
          <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-6 gap-3">
            <Link
              to="/hygiene"
              className="rounded-lg border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/60 hover:border-sky-500/40 p-3.5 space-y-2 transition-colors"
            >
              <div className="flex items-center justify-between">
                <span className="text-[11px] font-mono uppercase text-zinc-500">Health Score</span>
                <StatusBadge
                  variant={snapshot.healthScore >= 80 ? 'healthy' : 'warning'}
                  label={snapshot.healthScore >= 80 ? 'GOOD' : 'CHECK'}
                />
              </div>
              <div className="text-xl font-semibold font-mono tabular-nums">
                {snapshot.healthScore}
                <span className="text-xs text-zinc-400 font-normal">/100</span>
              </div>
              <div className="h-1.5 w-full rounded-full bg-zinc-200 dark:bg-zinc-800 overflow-hidden">
                <div
                  className={`h-full rounded-full ${scoreColor}`}
                  style={{ width: `${Math.min(100, Math.max(0, snapshot.healthScore))}%` }}
                />
              </div>
              <div className="text-[11px] text-zinc-500 dark:text-zinc-400 tabular-nums">
                {snapshot.hygiene.length} hygiene checks
              </div>
            </Link>

            {cards.map((c) => (
              <Link
                key={c.label}
                to={c.to}
                className="rounded-lg border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/60 hover:border-sky-500/40 p-3.5 space-y-1.5 transition-colors flex flex-col justify-between"
              >
                <div className="flex items-center justify-between">
                  <span className="text-[11px] font-mono uppercase text-zinc-500">{c.label}</span>
                  <StatusBadge
                    variant={c.healthy ? 'healthy' : 'critical'}
                    label={c.healthy ? 'OK' : 'ISSUE'}
                  />
                </div>
                <div className="text-xl font-semibold font-mono tabular-nums">{c.value}</div>
                <div className="text-[11px] text-zinc-500 dark:text-zinc-400 tabular-nums">
                  {c.sub}
                </div>
              </Link>
            ))}
          </div>

          {/* Node Capacity & Namespace Health Matrix */}
          <div className="grid grid-cols-1 lg:grid-cols-2 gap-4">
            {/* Nodes */}
            <div className="rounded-lg border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/60 p-4 space-y-3">
              <div className="flex items-center justify-between">
                <h2 className="text-xs font-mono uppercase tracking-wider text-zinc-500 flex items-center gap-1.5">
                  <Server className="w-3.5 h-3.5" /> Node Capacity ({snapshot.nodes.length})
                </h2>
                <Link
                  to="/nodes"
                  className="text-xs font-mono text-sky-600 dark:text-sky-400 hover:underline"
                >
                  All nodes
                </Link>
              </div>
              {snapshot.nodes.length === 0 ? (
                <p className="text-xs text-zinc-500">No nodes discovered yet.</p>
              ) : (
                <div className="space-y-2.5">
                  {snapshot.nodes.map((n) => {
                    const cpuUsed = parseCpuMillicores(n.cpuUsage)
                    const cpuTotal = parseCpuMillicores(n.cpuAllocatable)
                    const cpuPct = calcPercent(cpuUsed, cpuTotal)

                    const memUsed = parseMemoryBytes(n.memoryUsage)
                    const memTotal = parseMemoryBytes(n.memoryAllocatable)
                    const memPct = calcPercent(memUsed, memTotal)

                    const podCount = snapshot.pods.filter((p) => p.nodeName === n.name).length

                    return (
                      <Link
                        key={n.name}
                        to={`/topology?preset=compute&focus=${encodeURIComponent(`Node:${n.name}`)}`}
                        className="block rounded-md border border-zinc-200 dark:border-zinc-800 hover:border-sky-500/40 p-3 space-y-2 transition-colors"
                      >
                        <div className="flex items-center justify-between gap-2">
                          <div className="flex items-center gap-2 min-w-0">
                            <span
                              className={`w-2 h-2 rounded-full shrink-0 ${
                                n.ready && n.conditions.length === 0
                                  ? 'bg-emerald-500'
                                  : 'bg-red-500'
                              }`}
                            />
                            <span className="text-xs font-mono font-semibold truncate">
                              {n.name}
                            </span>
                          </div>
                          <span className="text-[11px] font-mono text-zinc-500 tabular-nums shrink-0">
                            {podCount} pods
                          </span>
                        </div>

                        <div className="grid grid-cols-2 gap-3 text-[11px] font-mono tabular-nums">
                          <UsageBar
                            label="CPU"
                            percent={cpuPct}
                            detail={
                              n.cpuUsage
                                ? `${n.cpuUsage} / ${n.cpuAllocatable}`
                                : `${n.cpuAllocatable} alloc`
                            }
                          />
                          <UsageBar
                            label="MEM"
                            percent={memPct}
                            detail={
                              memUsed !== null
                                ? `${formatBytesShort(memUsed)} / ${formatBytesShort(memTotal)}`
                                : `${formatBytesShort(memTotal)} alloc`
                            }
                          />
                        </div>
                      </Link>
                    )
                  })}
                </div>
              )}
            </div>

            {/* Namespace Matrix */}
            <div className="rounded-lg border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/60 p-4 space-y-3">
              <div className="flex items-center justify-between">
                <h2 className="text-xs font-mono uppercase tracking-wider text-zinc-500">
                  Namespace Health ({namespaceMatrix.length})
                </h2>
                <span className="text-[11px] font-mono text-zinc-400">Click to open Topology</span>
              </div>
              {namespaceMatrix.length === 0 ? (
                <p className="text-xs text-zinc-500">No namespaces discovered yet.</p>
              ) : (
                <div className="divide-y divide-zinc-100 dark:divide-zinc-800/80 max-h-[290px] overflow-y-auto">
                  {namespaceMatrix.map(([ns, stats]) => {
                    const hasIssue = stats.incidents > 0 || stats.unhealthyPods > 0
                    return (
                      <Link
                        key={ns}
                        to={`/topology?ns=${encodeURIComponent(ns)}&preset=traffic`}
                        className="py-2 px-2 -mx-2 rounded-md hover:bg-zinc-50 dark:hover:bg-zinc-800/50 flex items-center justify-between gap-2 text-xs font-mono tabular-nums"
                      >
                        <div className="flex items-center gap-2 min-w-0">
                          <span
                            className={`w-1.5 h-1.5 rounded-full shrink-0 ${
                              hasIssue ? 'bg-red-500' : 'bg-emerald-500'
                            }`}
                          />
                          <span className="font-medium truncate">{ns}</span>
                        </div>
                        <div className="flex items-center gap-3 text-[11px] text-zinc-500 shrink-0">
                          <span>{stats.workloads} wl</span>
                          <span>{stats.pods} pods</span>
                          <span>{stats.services} svc</span>
                          {hasIssue && (
                            <span className="text-red-600 dark:text-red-400 font-medium">
                              {stats.incidents > 0
                                ? `${stats.incidents} inc`
                                : `${stats.unhealthyPods} err`}
                            </span>
                          )}
                          <ArrowRight className="w-3 h-3 text-zinc-400" />
                        </div>
                      </Link>
                    )
                  })}
                </div>
              )}
            </div>
          </div>

          {/* Incidents, Top Consumers & Collectors */}
          {topPods.length > 0 && (
            <div className="rounded-lg border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/60 p-4 space-y-3">
              <div className="flex items-center justify-between">
                <h2 className="text-xs font-mono uppercase tracking-wider text-zinc-500">
                  Top Pod Resource Consumers
                </h2>
                <Link
                  to="/workloads"
                  className="text-xs font-mono text-sky-600 dark:text-sky-400 hover:underline"
                >
                  All pods
                </Link>
              </div>
              <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-2.5">
                {topPods.map(({ pod }) => (
                  <Link
                    key={`${pod.namespace}/${pod.name}`}
                    to={`/topology?focus=${encodeURIComponent(`Pod:${pod.namespace}/${pod.name}`)}&ns=${encodeURIComponent(pod.namespace)}`}
                    className="rounded-md border border-zinc-200 dark:border-zinc-800 hover:border-sky-500/40 p-2.5 flex items-center justify-between gap-2 text-xs font-mono tabular-nums transition-colors"
                  >
                    <div className="min-w-0">
                      <div className="font-medium truncate">{pod.name}</div>
                      <div className="text-[10px] text-zinc-500 truncate">
                        {pod.namespace} {pod.nodeName ? `· ${pod.nodeName}` : ''}
                      </div>
                    </div>
                    <div className="text-right shrink-0 text-[11px]">
                      <div className="text-zinc-900 dark:text-zinc-100 font-medium">
                        {pod.memoryUsage ?? '-'}
                      </div>
                      <div className="text-[10px] text-zinc-500">{pod.cpuUsage ?? '-'}</div>
                    </div>
                  </Link>
                ))}
              </div>
            </div>
          )}

          <div className="grid grid-cols-1 lg:grid-cols-2 gap-4">
            <div className="rounded-lg border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/60 p-4 space-y-3">
              <div className="flex items-center justify-between">
                <h2 className="text-xs font-mono uppercase tracking-wider text-zinc-500">
                  Top Active Incidents ({scopedIncidents.length})
                </h2>
                <Link
                  to="/incidents"
                  className="text-xs font-mono text-sky-600 dark:text-sky-400 hover:underline"
                >
                  View all
                </Link>
              </div>
              {scopedIncidents.length === 0 ? (
                <p className="text-xs text-zinc-500">No active incidents detected.</p>
              ) : (
                <div className="space-y-2">
                  {scopedIncidents.slice(0, 5).map((inc) => (
                    <Link
                      key={inc.id}
                      to={`/incidents/${encodeURIComponent(inc.id)}`}
                      className="block rounded-md border border-zinc-200 dark:border-zinc-800 p-2.5 hover:border-sky-500/40 space-y-1 transition-colors"
                    >
                      <div className="flex items-center justify-between gap-2">
                        <StatusBadge
                          variant={inc.severity === 'Critical' ? 'critical' : 'warning'}
                          label={inc.severity}
                        />
                        <span className="text-[11px] font-mono tabular-nums text-zinc-500">
                          {inc.confidence}% confidence
                        </span>
                      </div>
                      <div className="text-xs font-medium truncate">{inc.title}</div>
                    </Link>
                  ))}
                </div>
              )}
            </div>

            <div className="rounded-lg border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/60 p-4 space-y-3">
              <div className="flex items-center justify-between">
                <h2 className="text-xs font-mono uppercase tracking-wider text-zinc-500">
                  Collector Health
                </h2>
                <span className="text-[11px] font-mono text-zinc-500">
                  Metrics Server:{' '}
                  <span
                    className={
                      snapshot.metricsAvailable
                        ? 'text-emerald-600 dark:text-emerald-400'
                        : 'text-zinc-500'
                    }
                  >
                    {snapshot.metricsAvailable ? 'available' : 'unavailable'}
                  </span>
                </span>
              </div>
              <div className="grid grid-cols-2 sm:grid-cols-3 gap-2">
                {snapshot.collectionHealth.map((ch) => (
                  <div
                    key={ch.kind}
                    className="px-2.5 py-1.5 rounded-md border border-zinc-200 dark:border-zinc-800 flex items-center justify-between text-[11px] font-mono tabular-nums"
                  >
                    <span className="truncate">{ch.kind}</span>
                    <span
                      className={
                        ch.ok ? 'text-emerald-600 dark:text-emerald-400' : 'text-red-500'
                      }
                    >
                      {ch.ok ? ch.count : 'ERR'}
                    </span>
                  </div>
                ))}
              </div>
            </div>
          </div>
        </>
      )}
    </div>
  )
}

function UsageBar({
  label,
  percent,
  detail,
}: {
  label: string
  percent: number | null
  detail: string
}) {
  const barColor =
    percent === null
      ? 'bg-zinc-300 dark:bg-zinc-700'
      : percent >= 85
        ? 'bg-red-500'
        : percent >= 70
          ? 'bg-amber-500'
          : 'bg-sky-500'

  return (
    <div className="space-y-1">
      <div className="flex items-center justify-between text-[10px] text-zinc-500">
        <span>{label}</span>
        <span>{percent !== null ? `${percent}%` : detail}</span>
      </div>
      <div className="h-1.5 rounded-full bg-zinc-200 dark:bg-zinc-800 overflow-hidden">
        <div
          className={`h-full rounded-full ${barColor}`}
          style={{ width: `${percent ?? 0}%` }}
        />
      </div>
      {percent !== null && <div className="text-[10px] text-zinc-400 truncate">{detail}</div>}
    </div>
  )
}
