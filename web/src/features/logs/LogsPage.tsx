import { useEffect, useMemo, useRef, useState } from 'react'
import { useSearchParams } from 'react-router-dom'
import { useQuery } from '@tanstack/react-query'
import { Copy, Download, Pause, Play, Radio } from 'lucide-react'
import { fetchPodLogs, withAuthUrl } from '../../api/client'
import { EmptyState, ErrorBanner, LoadingSkeleton } from '../../components/Skeleton'
import { useToast } from '../../components/ToastProvider'
import type { MonitorSnapshot } from '../../types'
import { copyTextSafely, downloadFile } from '../../utils/export'

export function LogsPage({ snapshot }: { snapshot: MonitorSnapshot }) {
  const { pushToast } = useToast()
  const [searchParams, setSearchParams] = useSearchParams()
  const paramNs = searchParams.get('ns')
  const paramPod = searchParams.get('pod')
  const paramContainer = searchParams.get('container')
  const paramPrevious = searchParams.get('previous') === '1' || searchParams.get('previous') === 'true'
  const paramFollow = searchParams.get('follow') === '1' || searchParams.get('follow') === 'true'

  const [selectedPodKey, setSelectedPodKey] = useState<string>(() =>
    paramNs && paramPod ? `${paramNs}/${paramPod}` : '',
  )
  const [container, setContainer] = useState<string>(() => paramContainer ?? '')
  const [previous, setPrevious] = useState(paramPrevious)
  const [tail, setTail] = useState(200)
  const [liveFollow, setLiveFollow] = useState(paramFollow && !paramPrevious)
  const [paused, setPaused] = useState(false)
  const [highlightPattern, setHighlightPattern] = useState('ERROR|WARN|panic|Fatal')
  const [streamLines, setStreamLines] = useState<string[]>([])
  const [streamError, setStreamError] = useState<string | null>(null)
  const logContainerRef = useRef<HTMLDivElement>(null)

  // Sync deep-link query params when navigating from Topology / Workloads / Incidents
  useEffect(() => {
    if (paramNs && paramPod) {
      const key = `${paramNs}/${paramPod}`
      setSelectedPodKey(key)
      if (paramContainer) setContainer(paramContainer)
      setPrevious(paramPrevious)
      setLiveFollow(paramFollow && !paramPrevious)
    }
  }, [paramNs, paramPod, paramContainer, paramPrevious, paramFollow])

  const selectedPod = snapshot.pods.find((p) => `${p.namespace}/${p.name}` === selectedPodKey)

  useEffect(() => {
    if (!selectedPodKey && snapshot.pods.length > 0) {
      const firstUnhealthy = snapshot.pods.find((p) => p.issue) ?? snapshot.pods[0]
      setSelectedPodKey(`${firstUnhealthy.namespace}/${firstUnhealthy.name}`)
    }
  }, [snapshot.pods, selectedPodKey])

  const handlePodChange = (key: string) => {
    setSelectedPodKey(key)
    const [ns, pod] = key.split('/')
    if (ns && pod) {
      const next = new URLSearchParams(searchParams)
      next.set('ns', ns)
      next.set('pod', pod)
      next.delete('container')
      setSearchParams(next, { replace: true })
    }
  }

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
    enabled: Boolean(selectedPod) && !liveFollow,
    retry: 0,
  })

  useEffect(() => {
    if (!liveFollow || !selectedPod) {
      return
    }
    setStreamLines([])
    setStreamError(null)
    const params = new URLSearchParams()
    if (container) params.set('container', container)
    params.set('tail', String(tail))
    const url = withAuthUrl(
      `/api/pods/${encodeURIComponent(selectedPod.namespace)}/${encodeURIComponent(selectedPod.name)}/logs/stream?${params.toString()}`,
    )
    const source = new EventSource(url)
    source.addEventListener('log', (ev) => {
      if (paused) return
      const line = (ev as MessageEvent<string>).data
      setStreamLines((prev) => {
        const next = [...prev, line]
        return next.length > 2000 ? next.slice(next.length - 2000) : next
      })
    })
    source.addEventListener('log_error', (ev) => {
      setStreamError((ev as MessageEvent<string>).data)
    })
    source.onerror = () => {
      setStreamError('Log stream disconnected or pod container is not running')
    }
    return () => {
      source.close()
    }
  }, [liveFollow, selectedPod, container, tail, paused])

  useEffect(() => {
    if (liveFollow && !paused && logContainerRef.current) {
      logContainerRef.current.scrollTop = logContainerRef.current.scrollHeight
    }
  }, [streamLines, liveFollow, paused])

  const highlightRegex = useMemo(() => {
    const trimmed = highlightPattern.trim()
    if (!trimmed) return null
    try {
      return new RegExp(trimmed, 'i')
    } catch {
      return null
    }
  }, [highlightPattern])

  if (snapshot.pods.length === 0) {
    return <EmptyState title="No pods available" description="Waiting for pod list from cluster." />
  }

  const allContainers = selectedPod
    ? [...selectedPod.initContainers, ...selectedPod.containers]
    : []

  const displayedLogs = liveFollow
    ? streamLines
    : (logsQuery.data?.logs ?? '').split('\n')

  const kubectlCmd = selectedPod
    ? `kubectl logs ${liveFollow ? '-f ' : ''}${previous ? '--previous ' : ''}${selectedPod.name} -n ${selectedPod.namespace}${container ? ` -c ${container}` : ''} --tail=${tail}`
    : ''

  const handleCopyLogs = async () => {
    const ok = await copyTextSafely(displayedLogs.join('\n'))
    pushToast(ok ? 'Copied logs to clipboard' : 'Copy failed', ok ? 'success' : 'error')
  }

  const handleCopyKubectl = async () => {
    if (!kubectlCmd) return
    const ok = await copyTextSafely(kubectlCmd)
    pushToast(ok ? 'Copied kubectl command' : 'Copy failed', ok ? 'success' : 'error')
  }

  const handleDownloadLogs = () => {
    if (!selectedPod) return
    downloadFile(
      `${selectedPod.namespace}-${selectedPod.name}.log`,
      displayedLogs.join('\n'),
      'text/plain;charset=utf-8',
    )
  }

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h1 className="text-base font-semibold tracking-tight">Container Logs</h1>
          <p className="text-xs text-zinc-500 dark:text-zinc-400">
            Inspect current, <code className="font-mono">--previous</code>, or live-streamed SSE logs across all containers.
          </p>
        </div>
        {kubectlCmd && (
          <button
            type="button"
            onClick={handleCopyKubectl}
            className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded border border-zinc-300 dark:border-zinc-700 text-xs font-mono hover:bg-zinc-100 dark:hover:bg-zinc-800"
          >
            <Copy className="w-3.5 h-3.5" /> Copy kubectl logs
          </button>
        )}
      </div>

      <div className="flex flex-wrap items-center gap-2">
        <select
          value={selectedPodKey}
          onChange={(e) => handlePodChange(e.target.value)}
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
            disabled={liveFollow}
            onChange={(e) => setPrevious(e.target.checked)}
          />
          --previous
        </label>

        <button
          type="button"
          onClick={() => {
            setLiveFollow((v) => !v)
            setPaused(false)
            if (!liveFollow) setPrevious(false)
          }}
          className={`inline-flex items-center gap-1.5 text-xs font-mono px-2.5 py-1.5 rounded border transition-colors ${
            liveFollow
              ? 'border-emerald-500/50 bg-emerald-500/10 text-emerald-700 dark:text-emerald-300'
              : 'border-zinc-300 dark:border-zinc-700 hover:bg-zinc-100 dark:hover:bg-zinc-800'
          }`}
        >
          <Radio className="w-3.5 h-3.5" />
          {liveFollow ? 'Live Follow: ON' : 'Live Follow'}
        </button>

        {liveFollow && (
          <button
            type="button"
            onClick={() => setPaused((p) => !p)}
            className="inline-flex items-center gap-1.5 text-xs font-mono px-2.5 py-1.5 rounded border border-zinc-300 dark:border-zinc-700 hover:bg-zinc-100 dark:hover:bg-zinc-800"
          >
            {paused ? <Play className="w-3.5 h-3.5" /> : <Pause className="w-3.5 h-3.5" />}
            {paused ? 'Resume' : 'Pause'}
          </button>
        )}

        <select
          value={tail}
          onChange={(e) => setTail(Number(e.target.value))}
          className="px-2.5 py-1.5 rounded border border-zinc-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-xs font-mono"
        >
          <option value={100}>tail 100</option>
          <option value={200}>tail 200</option>
          <option value={500}>tail 500</option>
        </select>

        <input
          type="text"
          value={highlightPattern}
          onChange={(e) => setHighlightPattern(e.target.value)}
          placeholder="Highlight regex..."
          className="px-2.5 py-1.5 rounded border border-zinc-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-xs font-mono w-44"
        />

        <button
          type="button"
          onClick={handleCopyLogs}
          className="inline-flex items-center gap-1 text-xs font-mono px-2.5 py-1.5 rounded border border-zinc-300 dark:border-zinc-700 hover:bg-zinc-100 dark:hover:bg-zinc-800"
        >
          <Copy className="w-3.5 h-3.5" /> Copy
        </button>

        <button
          type="button"
          onClick={handleDownloadLogs}
          className="inline-flex items-center gap-1 text-xs font-mono px-2.5 py-1.5 rounded border border-zinc-300 dark:border-zinc-700 hover:bg-zinc-100 dark:hover:bg-zinc-800"
        >
          <Download className="w-3.5 h-3.5" /> Save
        </button>
      </div>

      {liveFollow && streamError && <ErrorBanner message={streamError} />}
      {!liveFollow && logsQuery.isLoading && <LoadingSkeleton rows={6} />}
      {!liveFollow && logsQuery.isError && (
        <ErrorBanner
          message={logsQuery.error instanceof Error ? logsQuery.error.message : 'Failed to load logs'}
          onRetry={() => logsQuery.refetch()}
        />
      )}

      {(liveFollow || logsQuery.data) && (
        <div className="rounded border border-zinc-200 dark:border-zinc-800 bg-zinc-950 text-zinc-100 overflow-hidden">
          <div className="px-3 py-2 border-b border-zinc-800 flex items-center justify-between text-[11px] font-mono text-zinc-400">
            <span>
              {selectedPod?.namespace}/{selectedPod?.name} {liveFollow ? '(SSE live)' : previous ? '(previous)' : '(current)'}
            </span>
            <span>
              {displayedLogs.filter(Boolean).length} lines
              {!liveFollow && logsQuery.data?.truncated ? ' (truncated)' : ''}
            </span>
          </div>
          <div
            ref={logContainerRef}
            className="p-3 text-xs font-mono overflow-x-auto max-h-[540px] overflow-y-auto leading-relaxed space-y-0.5"
          >
            {displayedLogs.length === 0 || (displayedLogs.length === 1 && !displayedLogs[0]) ? (
              <div className="text-zinc-500">No log output.</div>
            ) : (
              displayedLogs.map((line, idx) => {
                const matched = highlightRegex ? highlightRegex.test(line) : false
                return (
                  <div
                    key={idx}
                    className={
                      matched
                        ? 'bg-amber-500/15 text-amber-200 px-1 rounded whitespace-pre-wrap break-all'
                        : 'whitespace-pre-wrap break-all'
                    }
                  >
                    {line}
                  </div>
                )
              })
            )}
          </div>
        </div>
      )}
    </div>
  )
}
