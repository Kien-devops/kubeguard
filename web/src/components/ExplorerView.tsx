import { useCallback, useEffect, useState } from 'react'
import { RefreshCw } from 'lucide-react'
import type { ErrorEvent, MonitorSnapshot, PodSummary } from '../types'
import { stripAnsi } from '../utils/export'

interface ExplorerViewProps {
  snapshot: MonitorSnapshot
}

type ExplorerTab = 'nodes' | 'pods' | 'workloads' | 'network' | 'pvcs'

interface SelectedResource {
  kind: string
  namespace?: string
  name: string
  pod?: PodSummary
}

export function ExplorerView({ snapshot }: ExplorerViewProps) {
  const [subTab, setSubTab] = useState<ExplorerTab>('pods')
  const [selected, setSelected] = useState<SelectedResource | null>(null)
  const [events, setEvents] = useState<ErrorEvent[]>([])
  const [logs, setLogs] = useState<string>('')
  const [previousLogs, setPreviousLogs] = useState<boolean>(false)
  const [selectedContainer, setSelectedContainer] = useState<string>('')
  const [loadingLogs, setLoadingLogs] = useState<boolean>(false)

  const fetchDetails = useCallback(async (res: SelectedResource, prev: boolean, container?: string) => {
    const evParams = new URLSearchParams({ kind: res.kind, name: res.name })
    if (res.namespace) evParams.set('namespace', res.namespace)

    fetch(`/api/events?${evParams.toString()}`)
      .then((r) => (r.ok ? r.json() : []))
      .then((data: ErrorEvent[]) => setEvents(Array.isArray(data) ? data : []))
      .catch(() => setEvents([]))

    if (res.kind === 'Pod' && res.namespace) {
      setLoadingLogs(true)
      const logParams = new URLSearchParams({
        previous: String(prev),
        tail: '120',
      })
      const targetContainer = container || res.pod?.containers?.[0]
      if (targetContainer) {
        logParams.set('container', targetContainer)
      }
      fetch(
        `/api/pods/${encodeURIComponent(res.namespace)}/${encodeURIComponent(
          res.name,
        )}/logs?${logParams.toString()}`,
      )
        .then((r) => r.json())
        .then((data: { logs?: string; error?: string }) => {
          setLogs(data.logs ?? data.error ?? 'No logs available.')
        })
        .catch(() => setLogs('Failed to fetch pod logs.'))
        .finally(() => setLoadingLogs(false))
    } else {
      setLogs('')
    }
  }, [])

  useEffect(() => {
    if (selected) {
      fetchDetails(selected, previousLogs, selectedContainer)
    }
  }, [selected, previousLogs, selectedContainer, fetchDetails])

  return (
    <div className="space-y-4">
      <div className="flex items-center gap-2 border-b border-zinc-800 pb-3">
        {(
          [
            ['nodes', `Nodes (${snapshot.nodes.length})`],
            ['pods', `Pods (${snapshot.pods.length})`],
            ['workloads', `Workloads (${snapshot.workloads?.length ?? 0})`],
            [
              'network',
              `Services & Ingress (${snapshot.services.length + snapshot.ingresses.length})`,
            ],
            ['pvcs', `PVCs (${snapshot.pvcs.length})`],
          ] as Array<[ExplorerTab, string]>
        ).map(([key, label]) => (
          <button
            key={key}
            type="button"
            onClick={() => {
              setSubTab(key)
              setSelected(null)
            }}
            className={`px-3 py-1.5 rounded text-xs font-mono border transition-colors ${
              subTab === key
                ? 'border-slate-500 bg-zinc-800 text-zinc-100'
                : 'border-zinc-800 bg-zinc-900/50 text-zinc-400 hover:text-zinc-200'
            }`}
          >
            {label}
          </button>
        ))}
      </div>

      <div className="grid grid-cols-1 lg:grid-cols-12 gap-4">
        <div
          className={`${
            selected ? 'lg:col-span-7' : 'lg:col-span-12'
          } border border-zinc-800 bg-zinc-900/50 rounded-lg overflow-x-auto max-h-[640px] overflow-y-auto`}
        >
          {subTab === 'nodes' && (
            <table className="w-full text-left text-xs font-mono">
              <thead className="bg-zinc-900 text-zinc-400 border-b border-zinc-800">
                <tr>
                  <th className="p-3">Name</th>
                  <th className="p-3">Status</th>
                  <th className="p-3">CPU (Cap / Alloc / Use)</th>
                  <th className="p-3">Memory (Cap / Alloc / Use)</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-zinc-800/70">
                {snapshot.nodes.map((n) => (
                  <tr
                    key={n.name}
                    onClick={() => setSelected({ kind: 'Node', name: n.name })}
                    className="hover:bg-zinc-800/50 cursor-pointer"
                  >
                    <td className="p-3 text-zinc-100">{n.name}</td>
                    <td className="p-3">
                      <span className={n.ready ? 'text-emerald-400' : 'text-red-400'}>
                        {n.ready ? 'Ready' : 'NotReady'}
                      </span>
                      {n.conditions.length > 0 && (
                        <span className="ml-2 text-amber-400">({n.conditions.join(', ')})</span>
                      )}
                    </td>
                    <td className="p-3 text-zinc-300">
                      {n.cpuCapacity} / {n.cpuAllocatable} / {n.cpuUsage ?? '-'}
                    </td>
                    <td className="p-3 text-zinc-300">
                      {n.memoryCapacity} / {n.memoryAllocatable} / {n.memoryUsage ?? '-'}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}

          {subTab === 'pods' && (
            <table className="w-full text-left text-xs font-mono">
              <thead className="bg-zinc-900 text-zinc-400 border-b border-zinc-800">
                <tr>
                  <th className="p-3">Namespace</th>
                  <th className="p-3">Pod</th>
                  <th className="p-3">Phase</th>
                  <th className="p-3">Ready</th>
                  <th className="p-3">Restarts</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-zinc-800/70">
                {snapshot.pods.map((p) => (
                  <tr
                    key={`${p.namespace}/${p.name}`}
                    onClick={() => {
                      setSelectedContainer(p.containers?.[0] ?? '')
                      setSelected({
                        kind: 'Pod',
                        namespace: p.namespace,
                        name: p.name,
                        pod: p,
                      })
                    }}
                    className="hover:bg-zinc-800/50 cursor-pointer"
                  >
                    <td className="p-3 text-zinc-400">{p.namespace}</td>
                    <td className="p-3 text-zinc-100">{p.name}</td>
                    <td className="p-3">
                      <span
                        className={
                          p.issue
                            ? 'text-red-400'
                            : p.phase === 'Running' || p.phase === 'Succeeded'
                              ? 'text-emerald-400'
                              : 'text-amber-400'
                        }
                      >
                        {p.issue ? p.issue : p.phase}
                      </span>
                    </td>
                    <td className="p-3 text-zinc-300">{p.ready}</td>
                    <td className="p-3 text-zinc-300">{p.restarts}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}

          {subTab === 'workloads' && (
            <table className="w-full text-left text-xs font-mono">
              <thead className="bg-zinc-900 text-zinc-400 border-b border-zinc-800">
                <tr>
                  <th className="p-3">Kind</th>
                  <th className="p-3">Namespace</th>
                  <th className="p-3">Name</th>
                  <th className="p-3">Ready / Desired</th>
                  <th className="p-3">Status</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-zinc-800/70">
                {(snapshot.workloads ?? []).map((w) => (
                  <tr
                    key={`${w.kind}/${w.namespace}/${w.name}`}
                    onClick={() =>
                      setSelected({ kind: w.kind, namespace: w.namespace, name: w.name })
                    }
                    className="hover:bg-zinc-800/50 cursor-pointer"
                  >
                    <td className="p-3 text-zinc-400">{w.kind}</td>
                    <td className="p-3 text-zinc-400">{w.namespace}</td>
                    <td className="p-3 text-zinc-100">{w.name}</td>
                    <td className="p-3 text-zinc-300">
                      {w.ready}/{w.desired}
                    </td>
                    <td className="p-3">
                      <span className={w.healthy ? 'text-emerald-400' : 'text-amber-400'}>
                        {w.healthy ? 'Healthy' : w.issue ?? 'Degraded'}
                      </span>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}

          {subTab === 'network' && (
            <div className="divide-y divide-zinc-800">
              <table className="w-full text-left text-xs font-mono">
                <thead className="bg-zinc-900 text-zinc-400 border-b border-zinc-800">
                  <tr>
                    <th className="p-3">Namespace</th>
                    <th className="p-3">Service</th>
                    <th className="p-3">Type</th>
                    <th className="p-3">ClusterIP</th>
                    <th className="p-3">Ready Endpoints</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-zinc-800/70">
                  {snapshot.services.map((s) => (
                    <tr
                      key={`${s.namespace}/${s.name}`}
                      onClick={() =>
                        setSelected({ kind: 'Service', namespace: s.namespace, name: s.name })
                      }
                      className="hover:bg-zinc-800/50 cursor-pointer"
                    >
                      <td className="p-3 text-zinc-400">{s.namespace}</td>
                      <td className="p-3 text-zinc-100">{s.name}</td>
                      <td className="p-3 text-zinc-300">{s.serviceType}</td>
                      <td className="p-3 text-zinc-300">{s.clusterIp}</td>
                      <td className="p-3">
                        <span className={s.healthy ? 'text-emerald-400' : 'text-red-400'}>
                          {s.readyEndpoints}
                        </span>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>

              {snapshot.ingresses.length > 0 && (
                <table className="w-full text-left text-xs font-mono">
                  <thead className="bg-zinc-900 text-zinc-400 border-b border-zinc-800">
                    <tr>
                      <th className="p-3">Namespace</th>
                      <th className="p-3">Ingress</th>
                      <th className="p-3">Hosts</th>
                      <th className="p-3">Status</th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-zinc-800/70">
                    {snapshot.ingresses.map((ing) => (
                      <tr
                        key={`${ing.namespace}/${ing.name}`}
                        onClick={() =>
                          setSelected({
                            kind: 'Ingress',
                            namespace: ing.namespace,
                            name: ing.name,
                          })
                        }
                        className="hover:bg-zinc-800/50 cursor-pointer"
                      >
                        <td className="p-3 text-zinc-400">{ing.namespace}</td>
                        <td className="p-3 text-zinc-100">{ing.name}</td>
                        <td className="p-3 text-zinc-300">{ing.hosts.join(', ') || '*'}</td>
                        <td className="p-3">
                          <span className={ing.healthy ? 'text-emerald-400' : 'text-amber-400'}>
                            {ing.healthy ? 'Healthy' : ing.issue}
                          </span>
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              )}
            </div>
          )}

          {subTab === 'pvcs' && (
            <table className="w-full text-left text-xs font-mono">
              <thead className="bg-zinc-900 text-zinc-400 border-b border-zinc-800">
                <tr>
                  <th className="p-3">Namespace</th>
                  <th className="p-3">PVC</th>
                  <th className="p-3">Phase</th>
                  <th className="p-3">StorageClass</th>
                  <th className="p-3">Capacity</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-zinc-800/70">
                {snapshot.pvcs.map((pvc) => (
                  <tr
                    key={`${pvc.namespace}/${pvc.name}`}
                    onClick={() =>
                      setSelected({
                        kind: 'PersistentVolumeClaim',
                        namespace: pvc.namespace,
                        name: pvc.name,
                      })
                    }
                    className="hover:bg-zinc-800/50 cursor-pointer"
                  >
                    <td className="p-3 text-zinc-400">{pvc.namespace}</td>
                    <td className="p-3 text-zinc-100">{pvc.name}</td>
                    <td className="p-3">
                      <span className={pvc.healthy ? 'text-emerald-400' : 'text-amber-400'}>
                        {pvc.phase}
                      </span>
                    </td>
                    <td className="p-3 text-zinc-300">{pvc.storageClass ?? '-'}</td>
                    <td className="p-3 text-zinc-300">{pvc.capacity ?? '-'}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </div>

        {/* Resource Inspector */}
        {selected && (
          <div className="lg:col-span-5 border border-zinc-800 bg-zinc-900/60 rounded-lg p-4 space-y-4 max-h-[640px] overflow-y-auto">
            <div className="flex items-center justify-between border-b border-zinc-800 pb-3">
              <div>
                <h3 className="font-mono text-sm font-semibold text-zinc-100">
                  {selected.kind}/{selected.name}
                </h3>
                <p className="font-mono text-xs text-zinc-400">
                  namespace: {selected.namespace ?? 'cluster'}
                </p>
              </div>
              <button
                type="button"
                onClick={() => fetchDetails(selected, previousLogs, selectedContainer)}
                className="p-1.5 rounded border border-zinc-700 bg-zinc-950 hover:bg-zinc-800 text-zinc-300"
                title="Refresh"
              >
                <RefreshCw className="w-3.5 h-3.5" />
              </button>
            </div>

            <div>
              <h4 className="text-xs uppercase tracking-wider text-zinc-400 mb-1.5">
                Events ({events.length})
              </h4>
              {events.length === 0 ? (
                <p className="font-mono text-xs text-zinc-500">No events found.</p>
              ) : (
                <div className="space-y-1.5">
                  {events.map((ev, i) => (
                    <div
                      key={i}
                      className="bg-zinc-950 border border-zinc-800 rounded p-2 font-mono text-xs"
                    >
                      <div className="text-amber-300">
                        {ev.reason} ({ev.eventType ?? 'Normal'})
                      </div>
                      <div className="text-zinc-300 mt-0.5">{ev.message}</div>
                    </div>
                  ))}
                </div>
              )}
            </div>

            {selected.kind === 'Pod' && (
              <div>
                <div className="flex flex-wrap items-center justify-between gap-2 mb-1.5">
                  <h4 className="text-xs uppercase tracking-wider text-zinc-400">
                    Container Logs
                  </h4>
                  <div className="flex items-center gap-3">
                    {selected.pod?.containers && selected.pod.containers.length > 1 && (
                      <select
                        value={selectedContainer || selected.pod.containers[0]}
                        onChange={(e) => setSelectedContainer(e.target.value)}
                        className="bg-zinc-950 border border-zinc-800 rounded px-2 py-0.5 text-xs font-mono text-zinc-200 focus:outline-none focus:border-slate-500"
                      >
                        {selected.pod.containers.map((c) => (
                          <option key={c} value={c}>
                            {c}
                          </option>
                        ))}
                      </select>
                    )}
                    <label className="inline-flex items-center gap-1.5 text-xs font-mono text-zinc-300 cursor-pointer">
                      <input
                        type="checkbox"
                        checked={previousLogs}
                        onChange={(e) => setPreviousLogs(e.target.checked)}
                        className="accent-slate-400"
                      />
                      --previous
                    </label>
                  </div>
                </div>
                <pre className="bg-zinc-950 border border-zinc-800 rounded p-3 font-mono text-xs text-zinc-200 max-h-72 overflow-auto whitespace-pre-wrap">
                  {loadingLogs ? 'Loading logs...' : logs ? stripAnsi(logs) : '(empty)'}
                </pre>
              </div>
            )}
          </div>
        )}
      </div>
    </div>
  )
}
