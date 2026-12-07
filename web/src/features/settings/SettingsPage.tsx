import { useState } from 'react'
import { getApiToken, setApiToken, withAuthUrl } from '../../api/client'
import { useToast } from '../../components/ToastProvider'
import type { HealthResponse, MonitorSnapshot } from '../../types'
import type { ThemeMode } from '../../hooks/useTheme'

export function SettingsPage({
  health,
  snapshot,
  theme,
  onToggleTheme,
}: {
  health: HealthResponse | null
  snapshot: MonitorSnapshot
  theme: ThemeMode
  onToggleTheme: () => void
}) {
  const { pushToast } = useToast()
  const [tokenInput, setTokenInput] = useState(() => getApiToken())

  const handleSaveToken = () => {
    setApiToken(tokenInput)
    pushToast(
      tokenInput.trim() ? 'API Bearer token saved to browser storage' : 'API Bearer token cleared',
      'success',
    )
  }

  return (
    <div className="space-y-5">
      <div>
        <h1 className="text-base font-semibold tracking-tight">Settings &amp; Observability</h1>
        <p className="text-xs text-zinc-500 dark:text-zinc-400">
          Active SystemMonitor CR configuration, theme preferences, and Prometheus metrics endpoint.
        </p>
      </div>

      <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
        <div className="rounded border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/60 p-4 space-y-2 text-xs font-mono">
          <div className="text-zinc-500 uppercase tracking-wider">Active SystemMonitor CR</div>
          {snapshot.activeMonitor ? (
            <>
              <div>
                Name: {snapshot.activeMonitor.namespace}/{snapshot.activeMonitor.name}
              </div>
              <div>Namespaces: {snapshot.activeMonitor.namespaces.join(', ')}</div>
              <div>Scan Interval: {snapshot.activeMonitor.scanIntervalSeconds}s</div>
              <div>Leader: {snapshot.activeMonitor.isLeader ? 'Yes' : 'No'}</div>
            </>
          ) : (
            <div className="text-zinc-500">Using default in-memory SystemMonitorSpec.</div>
          )}
        </div>

        <div className="rounded border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/60 p-4 space-y-3 text-xs font-mono">
          <div className="text-zinc-500 uppercase tracking-wider">Console &amp; Endpoints</div>
          <div>Version: {health?.version ?? '0.1.0'}</div>
          <div>
            Metrics Endpoint:{' '}
            <a
              href={withAuthUrl('/metrics')}
              target="_blank"
              rel="noreferrer"
              className="text-sky-600 dark:text-sky-400 hover:underline"
            >
              /metrics
            </a>
          </div>
          <button
            type="button"
            onClick={onToggleTheme}
            className="px-3 py-1.5 rounded border border-zinc-300 dark:border-zinc-700 hover:bg-zinc-100 dark:hover:bg-zinc-800"
          >
            Theme: {theme === 'dark' ? 'Dark Mode' : 'Light Mode'} (Click to switch)
          </button>
        </div>

        <div className="rounded border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/60 p-4 space-y-3 text-xs font-mono md:col-span-2">
          <div className="text-zinc-500 uppercase tracking-wider">
            API Bearer Token (Optional — matches KUBEGUARD_API_TOKEN)
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <input
              type="password"
              value={tokenInput}
              onChange={(e) => setTokenInput(e.target.value)}
              placeholder="Leave empty if KUBEGUARD_API_TOKEN is not set"
              className="flex-1 min-w-[240px] px-2.5 py-1.5 rounded border border-zinc-300 dark:border-zinc-700 bg-white dark:bg-zinc-950"
            />
            <button
              type="button"
              onClick={handleSaveToken}
              className="px-3 py-1.5 rounded bg-zinc-900 text-white dark:bg-zinc-100 dark:text-zinc-900 font-medium"
            >
              Save Token
            </button>
          </div>
        </div>
      </div>
    </div>
  )
}
