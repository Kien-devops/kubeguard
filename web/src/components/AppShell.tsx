import { useState, type ReactNode } from 'react'
import { NavLink } from 'react-router-dom'
import {
  Activity,
  AlertTriangle,
  Box,
  Cpu,
  FileText,
  GitBranch,
  HardDrive,
  History,
  LayoutDashboard,
  Menu,
  Moon,
  Network,
  Settings,
  ShieldCheck,
  CheckCircle2,
  Sun,
  X,
} from 'lucide-react'
import { CommandPalette } from './CommandPalette'
import type { HealthResponse, MonitorSnapshot } from '../types'
import type { ThemeMode } from '../hooks/useTheme'

interface NavItem {
  to: string
  label: string
  icon: ReactNode
  badge?: number
}

interface AppShellProps {
  health: HealthResponse | null
  snapshot: MonitorSnapshot
  sseConnected: boolean
  theme: ThemeMode
  onToggleTheme: () => void
  children: ReactNode
}

export function AppShell({
  health,
  snapshot,
  sseConnected,
  theme,
  onToggleTheme,
  children,
}: AppShellProps) {
  const [mobileOpen, setMobileOpen] = useState(false)

  const navItems: NavItem[] = [
    { to: '/', label: 'Overview', icon: <LayoutDashboard className="w-4 h-4" /> },
    {
      to: '/incidents',
      label: 'Incidents',
      icon: <Activity className="w-4 h-4" />,
      badge: snapshot.incidents.length,
    },
    {
      to: '/findings',
      label: 'Findings',
      icon: <AlertTriangle className="w-4 h-4" />,
      badge: snapshot.errors.length,
    },
    {
      to: '/hygiene',
      label: 'Hygiene',
      icon: <CheckCircle2 className="w-4 h-4" />,
      badge: snapshot.hygiene.length,
    },
    { to: '/workloads', label: 'Workloads', icon: <Box className="w-4 h-4" /> },
    { to: '/nodes', label: 'Nodes', icon: <Cpu className="w-4 h-4" /> },
    { to: '/network', label: 'Network', icon: <Network className="w-4 h-4" /> },
    { to: '/storage', label: 'Storage', icon: <HardDrive className="w-4 h-4" /> },
    { to: '/logs', label: 'Logs', icon: <FileText className="w-4 h-4" /> },
    { to: '/topology', label: 'Topology', icon: <GitBranch className="w-4 h-4" /> },
    { to: '/changes', label: 'Changes', icon: <History className="w-4 h-4" /> },
    { to: '/policies', label: 'Policies', icon: <ShieldCheck className="w-4 h-4" /> },
    { to: '/settings', label: 'Settings', icon: <Settings className="w-4 h-4" /> },
  ]

  const sidebarContent = (
    <div className="flex flex-col h-full">
      <div className="px-4 py-3.5 border-b border-zinc-200 dark:border-zinc-800 flex items-center justify-between">
        <div>
          <div className="text-sm font-semibold tracking-tight text-zinc-900 dark:text-zinc-100">
            KubeGuard
          </div>
          <div className="text-[11px] font-mono text-zinc-500 dark:text-zinc-400">
            Incident &amp; RCA Console
          </div>
        </div>
        <button
          type="button"
          onClick={() => setMobileOpen(false)}
          className="lg:hidden p-1 rounded text-zinc-500 hover:text-zinc-800 dark:hover:text-zinc-200"
          aria-label="Close navigation"
        >
          <X className="w-4 h-4" />
        </button>
      </div>

      <nav className="flex-1 overflow-y-auto p-2.5 space-y-0.5" aria-label="Primary">
        {navItems.map((item) => (
          <NavLink
            key={item.to}
            to={item.to}
            end={item.to === '/'}
            onClick={() => setMobileOpen(false)}
            className={({ isActive }) =>
              `flex items-center justify-between px-2.5 py-1.5 rounded text-xs font-medium transition-colors ${
                isActive
                  ? 'bg-sky-500/10 text-sky-700 dark:text-sky-300 border border-sky-500/30'
                  : 'text-zinc-600 dark:text-zinc-400 hover:bg-zinc-100 dark:hover:bg-zinc-800/60 hover:text-zinc-900 dark:hover:text-zinc-100 border border-transparent'
              }`
            }
          >
            <span className="flex items-center gap-2.5">
              {item.icon}
              <span>{item.label}</span>
            </span>
            {typeof item.badge === 'number' && item.badge > 0 && (
              <span className="px-1.5 py-0.5 rounded bg-zinc-200 dark:bg-zinc-800 text-[10px] font-mono text-zinc-700 dark:text-zinc-300">
                {item.badge}
              </span>
            )}
          </NavLink>
        ))}
      </nav>

      <div className="p-3 border-t border-zinc-200 dark:border-zinc-800 text-[11px] font-mono text-zinc-500 dark:text-zinc-400 space-y-1">
        <div>
          Cluster:{' '}
          <span className="text-zinc-800 dark:text-zinc-200">
            {health?.k8sConnected ? health.cluster?.gitVersion ?? 'connected' : 'disconnected'}
          </span>
        </div>
        {snapshot.activeMonitor && (
          <div>
            Leader:{' '}
            <span className="text-zinc-800 dark:text-zinc-200">
              {snapshot.activeMonitor.isLeader ? 'active' : 'standby'}
            </span>
          </div>
        )}
      </div>
    </div>
  )

  return (
    <div className="min-h-screen bg-zinc-50 dark:bg-zinc-950 text-zinc-900 dark:text-zinc-100 flex">
      {/* Desktop Sidebar */}
      <aside className="hidden lg:block w-56 shrink-0 border-r border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/70">
        {sidebarContent}
      </aside>

      {/* Mobile Drawer */}
      {mobileOpen && (
        <div className="fixed inset-0 z-40 lg:hidden flex">
          <div
            className="fixed inset-0 bg-black/50"
            onClick={() => setMobileOpen(false)}
          />
          <aside className="relative z-50 w-64 bg-white dark:bg-zinc-900 border-r border-zinc-200 dark:border-zinc-800">
            {sidebarContent}
          </aside>
        </div>
      )}

      {/* Main Content */}
      <div className="flex-1 flex flex-col min-w-0">
        <header className="h-12 border-b border-zinc-200 dark:border-zinc-800 bg-white/80 dark:bg-zinc-900/70 px-4 flex items-center justify-between gap-3">
          <div className="flex items-center gap-2.5">
            <button
              type="button"
              onClick={() => setMobileOpen(true)}
              className="lg:hidden p-1.5 rounded border border-zinc-200 dark:border-zinc-800 text-zinc-600 dark:text-zinc-300"
              aria-label="Open navigation"
            >
              <Menu className="w-4 h-4" />
            </button>
            <div className="flex items-center gap-2 font-mono text-[11px]">
              <span
                className={`px-2 py-0.5 rounded border ${
                  health?.k8sConnected
                    ? 'border-emerald-500/30 bg-emerald-500/10 text-emerald-700 dark:text-emerald-300'
                    : 'border-amber-500/30 bg-amber-500/10 text-amber-800 dark:text-amber-300'
                }`}
              >
                {health?.k8sConnected ? health.cluster?.mode ?? 'connected' : 'disconnected'}
              </span>
              <span
                className={`px-2 py-0.5 rounded border ${
                  sseConnected
                    ? 'border-sky-500/30 bg-sky-500/10 text-sky-700 dark:text-sky-300'
                    : 'border-zinc-300 dark:border-zinc-700 text-zinc-500'
                }`}
              >
                {sseConnected ? 'LIVE SSE' : 'POLLING'}
              </span>
              {snapshot.stale && (
                <span className="px-2 py-0.5 rounded border border-amber-500/40 bg-amber-500/10 text-amber-800 dark:text-amber-300">
                  STALE SNAPSHOT
                </span>
              )}
            </div>
          </div>

          <div className="flex items-center gap-2">
            <CommandPalette snapshot={snapshot} />
            {snapshot.status.lastUpdated && (
              <span className="hidden sm:inline text-[11px] font-mono text-zinc-500 dark:text-zinc-400">
                Updated {new Date(snapshot.status.lastUpdated).toLocaleTimeString()}
              </span>
            )}
            <button
              type="button"
              onClick={onToggleTheme}
              className="p-1.5 rounded border border-zinc-200 dark:border-zinc-800 text-zinc-600 dark:text-zinc-300 hover:bg-zinc-100 dark:hover:bg-zinc-800"
              aria-label="Toggle color theme"
              title="Toggle light/dark mode"
            >
              {theme === 'dark' ? <Sun className="w-4 h-4" /> : <Moon className="w-4 h-4" />}
            </button>
          </div>
        </header>

        <main className="flex-1 p-4 sm:p-6 max-w-7xl w-full mx-auto">{children}</main>
      </div>
    </div>
  )
}
