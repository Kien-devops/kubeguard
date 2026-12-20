import { useState, type ReactNode } from 'react'
import { NavLink, useLocation } from 'react-router-dom'
import { useQuery } from '@tanstack/react-query'
import {
  Activity,
  AlertTriangle,
  Box,
  CheckCircle2,
  Cpu,
  FileText,
  GitBranch,
  HardDrive,
  History,
  Layers,
  LayoutDashboard,
  Menu,
  Moon,
  Network,
  PanelLeftClose,
  PanelLeftOpen,
  Plus,
  Settings,
  Shield,
  ShieldCheck,
  Sun,
  X,
} from 'lucide-react'
import { fetchPolicies } from '../api/client'
import { CreateResourceModal } from '../features/mutations/CreateResourceModal'
import { CommandPalette } from './CommandPalette'
import { useNamespace } from '../hooks/useNamespace'
import type { HealthResponse, MonitorSnapshot } from '../types'
import type { ThemeMode } from '../hooks/useTheme'

interface NavItem {
  to: string
  label: string
  icon: ReactNode
  badge?: number
  badgeAlert?: boolean
}

interface NavGroup {
  label: string
  items: NavItem[]
}

interface AppShellProps {
  health: HealthResponse | null
  snapshot: MonitorSnapshot
  sseConnected: boolean
  theme: ThemeMode
  onToggleTheme: () => void
  children: ReactNode
}

const SIDEBAR_COLLAPSED_KEY = 'kubeguard_sidebar_collapsed'

export function AppShell({
  health,
  snapshot,
  sseConnected,
  theme,
  onToggleTheme,
  children,
}: AppShellProps) {
  const location = useLocation()
  const { namespace, setNamespace, namespaces } = useNamespace()
  const [mobileOpen, setMobileOpen] = useState(false)
  const [createOpen, setCreateOpen] = useState(false)
  const { data: policies } = useQuery({
    queryKey: ['policies'],
    queryFn: fetchPolicies,
    staleTime: 15_000,
  })
  const mutationsEnabled = Boolean(policies?.mutations?.effectiveEnabled)
  const killSwitchActive = Boolean(policies?.autoRemediation?.killSwitch)
  const [collapsed, setCollapsed] = useState<boolean>(() => {
    try {
      return localStorage.getItem(SIDEBAR_COLLAPSED_KEY) === 'true'
    } catch {
      return false
    }
  })

  const toggleCollapsed = () => {
    setCollapsed((prev) => {
      const next = !prev
      try {
        localStorage.setItem(SIDEBAR_COLLAPSED_KEY, String(next))
      } catch {
        // ignore
      }
      return next
    })
  }

  const isFullBleed = location.pathname === '/topology' || location.pathname === '/logs'

  const navGroups: NavGroup[] = [
    {
      label: 'Observe',
      items: [
        { to: '/', label: 'Overview', icon: <LayoutDashboard className="w-4 h-4 shrink-0" /> },
        { to: '/topology', label: 'Topology', icon: <GitBranch className="w-4 h-4 shrink-0" /> },
        {
          to: '/incidents',
          label: 'Incidents',
          icon: <Activity className="w-4 h-4 shrink-0" />,
          badge: snapshot.incidents.filter((i) => !i.silenced).length,
          badgeAlert: snapshot.incidents.some((i) => !i.silenced && i.severity === 'Critical'),
        },
        {
          to: '/findings',
          label: 'Findings',
          icon: <AlertTriangle className="w-4 h-4 shrink-0" />,
          badge: snapshot.errors.length,
          badgeAlert: snapshot.errors.some((e) => e.severity === 'Critical'),
        },
      ],
    },
    {
      label: 'Cluster',
      items: [
        { to: '/workloads', label: 'Workloads', icon: <Box className="w-4 h-4 shrink-0" /> },
        { to: '/nodes', label: 'Nodes', icon: <Cpu className="w-4 h-4 shrink-0" /> },
        { to: '/network', label: 'Network', icon: <Network className="w-4 h-4 shrink-0" /> },
        { to: '/storage', label: 'Storage', icon: <HardDrive className="w-4 h-4 shrink-0" /> },
      ],
    },
    {
      label: 'Diagnostics',
      items: [
        { to: '/logs', label: 'Live Logs', icon: <FileText className="w-4 h-4 shrink-0" /> },
        {
          to: '/hygiene',
          label: 'Hygiene',
          icon: <CheckCircle2 className="w-4 h-4 shrink-0" />,
          badge: snapshot.hygiene.length,
        },
        { to: '/changes', label: 'Changes', icon: <History className="w-4 h-4 shrink-0" /> },
      ],
    },
    {
      label: 'System',
      items: [
        { to: '/policies', label: 'Policies', icon: <ShieldCheck className="w-4 h-4 shrink-0" /> },
        { to: '/settings', label: 'Settings', icon: <Settings className="w-4 h-4 shrink-0" /> },
      ],
    },
  ]

  const renderSidebar = (isMobile: boolean) => {
    const isCompact = !isMobile && collapsed
    return (
      <div className="flex flex-col h-full">
        <div
          className={`h-12 border-b border-zinc-200 dark:border-zinc-800 flex items-center ${
            isCompact ? 'justify-center px-2' : 'justify-between px-3.5'
          }`}
        >
          <div className="flex items-center gap-2 min-w-0">
            <div className="w-7 h-7 rounded-md bg-zinc-900 dark:bg-zinc-100 text-white dark:text-zinc-900 flex items-center justify-center shrink-0">
              <Shield className="w-3.5 h-3.5" />
            </div>
            {!isCompact && (
              <div className="min-w-0">
                <div className="text-xs font-semibold tracking-tight text-zinc-900 dark:text-zinc-100 leading-none">
                  KubeGuard
                </div>
                <div className="text-[10px] font-mono text-zinc-500 dark:text-zinc-400 mt-0.5 truncate">
                  Ops &amp; RCA Console
                </div>
              </div>
            )}
          </div>
          {isMobile ? (
            <button
              type="button"
              onClick={() => setMobileOpen(false)}
              className="p-1 rounded text-zinc-500 hover:text-zinc-800 dark:hover:text-zinc-200"
              aria-label="Close navigation"
            >
              <X className="w-4 h-4" />
            </button>
          ) : (
            !isCompact && (
              <button
                type="button"
                onClick={toggleCollapsed}
                className="p-1 rounded text-zinc-400 hover:text-zinc-700 dark:hover:text-zinc-200 hover:bg-zinc-100 dark:hover:bg-zinc-800"
                title="Collapse sidebar"
                aria-label="Collapse sidebar"
              >
                <PanelLeftClose className="w-3.5 h-3.5" />
              </button>
            )
          )}
        </div>

        <nav className="flex-1 overflow-y-auto px-2 py-3 space-y-4" aria-label="Primary">
          {navGroups.map((group) => (
            <div key={group.label} className="space-y-0.5">
              {!isCompact && (
                <div className="px-2 pb-1 text-[10px] font-mono uppercase tracking-wider text-zinc-400 dark:text-zinc-500">
                  {group.label}
                </div>
              )}
              {group.items.map((item) => (
                <NavLink
                  key={item.to}
                  to={item.to}
                  end={item.to === '/'}
                  onClick={() => setMobileOpen(false)}
                  title={isCompact ? item.label : undefined}
                  className={({ isActive }) =>
                    `relative flex items-center ${
                      isCompact ? 'justify-center px-2' : 'justify-between px-2.5'
                    } py-1.5 rounded-md text-xs font-medium transition-colors ${
                      isActive
                        ? 'bg-sky-500/10 text-sky-700 dark:text-sky-300 border border-sky-500/25'
                        : 'text-zinc-600 dark:text-zinc-400 hover:bg-zinc-100 dark:hover:bg-zinc-800/70 hover:text-zinc-900 dark:hover:text-zinc-100 border border-transparent'
                    }`
                  }
                >
                  <span className="flex items-center gap-2.5 min-w-0">
                    {item.icon}
                    {!isCompact && <span className="truncate">{item.label}</span>}
                  </span>
                  {!isCompact && typeof item.badge === 'number' && item.badge > 0 && (
                    <span
                      className={`px-1.5 py-0.5 rounded text-[10px] font-mono tabular-nums ${
                        item.badgeAlert
                          ? 'bg-red-500/15 text-red-700 dark:text-red-300'
                          : 'bg-zinc-200/80 dark:bg-zinc-800 text-zinc-700 dark:text-zinc-300'
                      }`}
                    >
                      {item.badge}
                    </span>
                  )}
                  {isCompact && typeof item.badge === 'number' && item.badge > 0 && (
                    <span
                      className={`absolute top-1 right-1 w-1.5 h-1.5 rounded-full ${
                        item.badgeAlert ? 'bg-red-500' : 'bg-sky-500'
                      }`}
                    />
                  )}
                </NavLink>
              ))}
            </div>
          ))}
        </nav>

        <div className="p-2.5 border-t border-zinc-200 dark:border-zinc-800 text-[11px] font-mono text-zinc-500 dark:text-zinc-400">
          {isCompact ? (
            <button
              type="button"
              onClick={toggleCollapsed}
              className="w-full flex items-center justify-center p-1.5 rounded-md hover:bg-zinc-100 dark:hover:bg-zinc-800 text-zinc-500 dark:text-zinc-400"
              title="Expand sidebar"
              aria-label="Expand sidebar"
            >
              <PanelLeftOpen className="w-4 h-4" />
            </button>
          ) : (
            <div className="space-y-1 px-1">
              <div className="flex items-center justify-between gap-2">
                <span className="text-zinc-400 dark:text-zinc-500">Cluster</span>
                <span className="text-zinc-800 dark:text-zinc-200 truncate">
                  {health?.k8sConnected ? health.cluster?.gitVersion ?? 'connected' : 'disconnected'}
                </span>
              </div>
              {snapshot.activeMonitor && (
                <div className="flex items-center justify-between gap-2">
                  <span className="text-zinc-400 dark:text-zinc-500">Leader</span>
                  <span className="text-zinc-800 dark:text-zinc-200">
                    {snapshot.activeMonitor.isLeader ? 'active' : 'standby'}
                  </span>
                </div>
              )}
            </div>
          )}
        </div>
      </div>
    )
  }

  return (
    <div className="min-h-screen bg-zinc-50 dark:bg-zinc-950 text-zinc-900 dark:text-zinc-100 flex">
      {/* Desktop Sidebar */}
      <aside
        className={`hidden lg:block shrink-0 border-r border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/70 transition-[width] duration-150 ${
          collapsed ? 'w-14' : 'w-56'
        }`}
      >
        <div className="sticky top-0 h-screen">{renderSidebar(false)}</div>
      </aside>

      {/* Mobile Drawer */}
      {mobileOpen && (
        <div className="fixed inset-0 z-40 lg:hidden flex">
          <div className="fixed inset-0 bg-black/50" onClick={() => setMobileOpen(false)} />
          <aside className="relative z-50 w-64 bg-white dark:bg-zinc-900 border-r border-zinc-200 dark:border-zinc-800">
            {renderSidebar(true)}
          </aside>
        </div>
      )}

      {/* Main Content */}
      <div className="flex-1 flex flex-col min-w-0">
        <header className="sticky top-0 z-20 h-12 border-b border-zinc-200 dark:border-zinc-800 bg-white/90 dark:bg-zinc-950/90 backdrop-blur-sm px-4 flex items-center justify-between gap-3">
          <div className="flex items-center gap-2.5 min-w-0">
            <button
              type="button"
              onClick={() => setMobileOpen(true)}
              className="lg:hidden p-1.5 rounded-md border border-zinc-200 dark:border-zinc-800 text-zinc-600 dark:text-zinc-300"
              aria-label="Open navigation"
            >
              <Menu className="w-4 h-4" />
            </button>

            {/* Global Namespace Selector */}
            <div className="flex items-center gap-1.5 px-2 py-1 rounded-md border border-zinc-200 dark:border-zinc-800 bg-zinc-50 dark:bg-zinc-900 text-xs font-mono">
              <Layers className="w-3.5 h-3.5 text-zinc-400 shrink-0" />
              <select
                aria-label="Global namespace filter"
                value={namespace}
                onChange={(e) => setNamespace(e.target.value)}
                className="bg-transparent text-xs font-mono text-zinc-800 dark:text-zinc-200 focus:outline-none max-w-[160px]"
              >
                <option value="all">ns: all ({namespaces.length})</option>
                {namespaces.map((ns) => (
                  <option key={ns} value={ns}>
                    ns: {ns}
                  </option>
                ))}
              </select>
            </div>

            <div className="hidden sm:flex items-center gap-1.5 font-mono text-[11px]">
              <span
                className={`inline-flex items-center gap-1.5 px-2 py-0.5 rounded-md border ${
                  health?.k8sConnected
                    ? 'border-emerald-500/30 bg-emerald-500/10 text-emerald-700 dark:text-emerald-300'
                    : 'border-amber-500/30 bg-amber-500/10 text-amber-800 dark:text-amber-300'
                }`}
              >
                <span
                  className={`w-1.5 h-1.5 rounded-full ${
                    health?.k8sConnected ? 'bg-emerald-500' : 'bg-amber-500'
                  }`}
                />
                {health?.k8sConnected ? health.cluster?.mode ?? 'connected' : 'disconnected'}
              </span>
              <span
                className={`px-2 py-0.5 rounded-md border ${
                  sseConnected
                    ? 'border-sky-500/30 bg-sky-500/10 text-sky-700 dark:text-sky-300'
                    : 'border-zinc-300 dark:border-zinc-700 text-zinc-500'
                }`}
              >
                {sseConnected ? 'LIVE SSE' : 'POLLING'}
              </span>
              {snapshot.stale && (
                <span className="px-2 py-0.5 rounded-md border border-amber-500/40 bg-amber-500/10 text-amber-800 dark:text-amber-300">
                  STALE
                </span>
              )}
            </div>
          </div>

          <div className="flex items-center gap-2 shrink-0">
            {mutationsEnabled && (
              <button
                type="button"
                onClick={() => setCreateOpen(true)}
                className="inline-flex items-center gap-1 px-2.5 py-1 rounded-md bg-zinc-900 text-white dark:bg-zinc-100 dark:text-zinc-900 hover:opacity-90 text-[11px] font-mono"
              >
                <Plus className="w-3.5 h-3.5" /> Create
              </button>
            )}
            {killSwitchActive && (
              <span className="hidden sm:inline-flex items-center gap-1 px-2 py-0.5 rounded-md border border-red-500/40 bg-red-500/10 text-red-600 dark:text-red-400 text-[10px] font-mono font-semibold">
                KILL SWITCH
              </span>
            )}
            <CommandPalette snapshot={snapshot} />
            {snapshot.status.lastUpdated && (
              <span className="hidden md:inline text-[11px] font-mono tabular-nums text-zinc-500 dark:text-zinc-400">
                {new Date(snapshot.status.lastUpdated).toLocaleTimeString()}
              </span>
            )}
            <button
              type="button"
              onClick={onToggleTheme}
              className="p-1.5 rounded-md border border-zinc-200 dark:border-zinc-800 text-zinc-600 dark:text-zinc-300 hover:bg-zinc-100 dark:hover:bg-zinc-800"
              aria-label="Toggle color theme"
              title="Toggle light/dark mode"
            >
              {theme === 'dark' ? <Sun className="w-4 h-4" /> : <Moon className="w-4 h-4" />}
            </button>
          </div>
        </header>

        <main
          className={`flex-1 w-full ${
            isFullBleed ? 'p-3 sm:p-4 max-w-none' : 'p-4 sm:p-6 max-w-[1440px] mx-auto'
          }`}
        >
          {children}
        </main>
      </div>
      <CreateResourceModal
        open={createOpen}
        onClose={() => setCreateOpen(false)}
        defaultNamespace={namespace !== 'all' ? namespace : 'default'}
      />
    </div>
  )
}
