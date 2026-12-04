import { useEffect, useState } from 'react'
import { ErrorsView } from './components/ErrorsView'
import { ExplorerView } from './components/ExplorerView'
import { OverviewView } from './components/OverviewView'
import type { ErrorComponent, HealthResponse, MonitorSnapshot } from './types'

type ActiveTab = 'errors' | 'overview' | 'explorer'

const EMPTY_SNAPSHOT: MonitorSnapshot = {
  status: {
    nodes: { healthy: 0, unhealthy: 0 },
    pods: { healthy: 0, unhealthy: 0 },
    services: { healthy: 0, unhealthy: 0 },
    pvcs: { healthy: 0, unhealthy: 0 },
    activeErrors: { critical: 0, warning: 0, total: 0 },
  },
  errors: [],
  nodes: [],
  pods: [],
  services: [],
  ingresses: [],
  pvcs: [],
}

export default function App() {
  const [activeTab, setActiveTab] = useState<ActiveTab>('errors')
  const [selectedComponent, setSelectedComponent] = useState<ErrorComponent | 'all'>('all')
  const [health, setHealth] = useState<HealthResponse | null>(null)
  const [snapshot, setSnapshot] = useState<MonitorSnapshot>(EMPTY_SNAPSHOT)
  const [sseConnected, setSseConnected] = useState<boolean>(false)

  useEffect(() => {
    const fetchHealth = () => {
      fetch('/healthz')
        .then((res) => res.json())
        .then((data: HealthResponse) => setHealth(data))
        .catch(() => setHealth(null))
    }

    fetchHealth()

    const source = new EventSource('/api/events/stream')
    source.onopen = () => setSseConnected(true)
    source.onerror = () => setSseConnected(false)
    source.addEventListener('snapshot', (ev) => {
      try {
        const parsed = JSON.parse((ev as MessageEvent).data) as MonitorSnapshot
        setSnapshot(parsed)
        if (parsed.status?.lastUpdated) {
          setHealth((prev) => (prev?.k8sConnected ? prev : (fetchHealth(), prev)))
        }
      } catch {
        // Ignore malformed SSE payload
      }
    })

    return () => {
      source.close()
    }
  }, [])

  const handleJumpToErrors = (component: ErrorComponent | 'all') => {
    setSelectedComponent(component)
    setActiveTab('errors')
  }

  return (
    <div className="min-h-screen bg-zinc-950 text-zinc-100">
      <header className="border-b border-zinc-800 bg-zinc-900/80">
        <div className="max-w-7xl mx-auto px-4 sm:px-6 py-3.5 flex flex-wrap items-center justify-between gap-4">
          <div className="flex items-center gap-4">
            <div>
              <h1 className="text-base font-semibold tracking-tight text-zinc-100">
                KubeGuard
              </h1>
              <p className="text-xs text-zinc-400">
                Kubernetes System Monitor &amp; Error Extractor
              </p>
            </div>
            <div className="hidden sm:flex items-center gap-2 font-mono text-xs">
              <span
                className={`px-2 py-0.5 rounded border ${
                  health?.k8sConnected
                    ? 'border-emerald-500/30 bg-emerald-500/10 text-emerald-300'
                    : 'border-amber-500/30 bg-amber-500/10 text-amber-300'
                }`}
              >
                {health?.k8sConnected
                  ? `${health.cluster?.gitVersion ?? 'k8s'} (${health.cluster?.mode ?? 'connected'})`
                  : 'k8s disconnected'}
              </span>
              <span
                className={`px-2 py-0.5 rounded border ${
                  sseConnected
                    ? 'border-slate-600 bg-zinc-900 text-slate-300'
                    : 'border-zinc-800 bg-zinc-950 text-zinc-500'
                }`}
              >
                {sseConnected ? 'LIVE' : 'OFFLINE'}
              </span>
              {snapshot.activeMonitor && (
                <span
                  className="px-2 py-0.5 rounded border border-zinc-800 bg-zinc-950 text-zinc-400"
                  title={`Active SystemMonitor CR (${snapshot.activeMonitor.namespace}/${snapshot.activeMonitor.name})`}
                >
                  CR: {snapshot.activeMonitor.name} ({snapshot.activeMonitor.namespaces.join(',')}) ·{' '}
                  {snapshot.activeMonitor.scanIntervalSeconds}s
                  {snapshot.activeMonitor.isLeader ? ' · Leader' : ' · Standby'}
                </span>
              )}
            </div>
          </div>

          <nav className="flex items-center gap-1.5 font-mono text-xs">
            <button
              type="button"
              onClick={() => setActiveTab('errors')}
              className={`px-3 py-1.5 rounded border transition-colors ${
                activeTab === 'errors'
                  ? 'border-slate-500 bg-zinc-800 text-zinc-100'
                  : 'border-zinc-800 bg-zinc-950 text-zinc-400 hover:text-zinc-200'
              }`}
            >
              All System Errors ({snapshot.errors.length})
            </button>
            <button
              type="button"
              onClick={() => setActiveTab('overview')}
              className={`px-3 py-1.5 rounded border transition-colors ${
                activeTab === 'overview'
                  ? 'border-slate-500 bg-zinc-800 text-zinc-100'
                  : 'border-zinc-800 bg-zinc-950 text-zinc-400 hover:text-zinc-200'
              }`}
            >
              System Overview
            </button>
            <button
              type="button"
              onClick={() => setActiveTab('explorer')}
              className={`px-3 py-1.5 rounded border transition-colors ${
                activeTab === 'explorer'
                  ? 'border-slate-500 bg-zinc-800 text-zinc-100'
                  : 'border-zinc-800 bg-zinc-950 text-zinc-400 hover:text-zinc-200'
              }`}
            >
              Component Explorer
            </button>
          </nav>
        </div>
      </header>

      <main className="max-w-7xl mx-auto px-4 sm:px-6 py-6">
        {activeTab === 'errors' && (
          <ErrorsView
            errors={snapshot.errors}
            selectedComponent={selectedComponent}
            onSelectedComponentChange={setSelectedComponent}
          />
        )}
        {activeTab === 'overview' && (
          <OverviewView
            snapshot={snapshot}
            onSelectComponentFilter={handleJumpToErrors}
          />
        )}
        {activeTab === 'explorer' && <ExplorerView snapshot={snapshot} />}
      </main>
    </div>
  )
}
