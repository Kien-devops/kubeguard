import { useEffect, useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { fetchPodLogs } from '../../api/client'
import { EmptyState, ErrorBanner, LoadingSkeleton } from '../../components/Skeleton'
import type { MonitorSnapshot } from '../../types'

export function LogsPage({ snapshot }: { snapshot: MonitorSnapshot }) {
  const [selectedPodKey, setSelectedPodKey] = useState<string>('')
  const [container, setContainer] = useState<string>('')
  const [previous, setPrevious] = useState(false)
  const [tail, setTail] = useState(200)

  const selectedPod = snapshot.pods.find((p) => `${p.namespace}/${p.name}` === selectedPodKey)

  useEffect(() => {
    if (!selectedPodKey && snapshot.pods.length > 0) {
      const firstUnhealthy = snapshot.pods.find((p) => p.issue) ?? snapshot.pods[0]
      setSelectedPodKey(`${firstUnhealthy.namespace}/${firstUnhealthy.name}`)
    }
  }, [snapshot.pods, selectedPodKey])

  useEffect(() => {
    if (selectedPod) {
      const all = [...selectedPod.initContainers, ...selectedPod.containers]
      if (all.length > 0 && !all.includes(container)) {
        setContainer(all[0])
      }
    }
  }, [selectedPod, container])

  const logsQuery = useQuery({
    queryKey: ['pod-logs', selectedPod?.namespace, selectedPod?.name, container, previous, tail],
    queryFn: () =>
      fetchPodLogs(selectedPod!.namespace, selectedPod!.name, {
        container: container || undefined,
        previous,
        tail,
      }),
    enabled: Boolean(selectedPod),
    retry: 0,
  })

  if (snapshot.pods.length === 0) {
    return <EmptyState title="No pods available" description="Waiting for pod list from cluster." />
  }

  const allContainers = selectedPod
    ? [...selectedPod.initContainers, ...selectedPod.containers]
    : []

  return (
    <div className="space-y-4">
      <div>
        <h1 className="text-base font-semibold tracking-tight">Container Logs</h1>
        <p className="text-xs text-zinc-500 dark:text-zinc-400">
          Inspect current and <code className="font-mono">--previous</code> logs across all containers and initContainers.
        </p>
      </div>

      <div className="flex flex-wrap items-center gap-2">
        <select
          value={selectedPodKey}
          onChange={(e) => setSelectedPodKey(e.target.value)}
          className="px-2.5 py-1.5 rounded border border-zinc-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-xs font-mono max-w-xs"
        >
          {snapshot.pods.map((p) => (
            <option key={`${p.namespace}/${p.name}`} value={`${p.namespace}/${p.name}`}>
              {p.namespace}/{p.name} {p.issue ? '(!)' : ''}
            </option>
          ))}
        </select>

        <select
          value={container}
          onChange={(e) => setContainer(e.target.value)}
          className="px-2.5 py-1.5 rounded border border-zinc-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-xs font-mono"
        >
          {allContainers.map((c) => (
            <option key={c} value={c}>
              container: {c}
            </option>
          ))}
        </select>

        <label className="inline-flex items-center gap-1.5 text-xs font-mono px-2.5 py-1.5 rounded border border-zinc-300 dark:border-zinc-700">
          <input
            type="checkbox"
            checked={previous}
            onChange={(e) => setPrevious(e.target.checked)}
          />
          --previous
        </label>

        <select
          value={tail}
          onChange={(e) => setTail(Number(e.target.value))}
          className="px-2.5 py-1.5 rounded border border-zinc-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-xs font-mono"
        >
          <option value={100}>tail 100</option>
          <option value={200}>tail 200</option>
          <option value={500}>tail 500</option>
        </select>
      </div>

      {logsQuery.error && (
        <ErrorBanner
          message={logsQuery.error instanceof Error ? logsQuery.error.message : 'Failed to fetch logs'}
          onRetry={() => logsQuery.refetch()}
        />
      )}

      {logsQuery.isLoading ? (
        <LoadingSkeleton rows={6} />
      ) : (
        <div className="rounded border border-zinc-200 dark:border-zinc-800 bg-zinc-950 text-zinc-200 p-3 font-mono text-[11px] overflow-x-auto max-h-[560px]">
          {logsQuery.data?.logs ? (
            <pre className="whitespace-pre-wrap break-words">{logsQuery.data.logs}</pre>
          ) : (
            <span className="text-zinc-500">No log lines returned.</span>
          )}
        </div>
      )}
    </div>
  )
}
