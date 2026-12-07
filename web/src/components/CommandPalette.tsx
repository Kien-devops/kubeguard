import { useEffect, useMemo, useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { Search } from 'lucide-react'
import type { MonitorSnapshot } from '../types'

interface PaletteItem {
  id: string
  group: string
  label: string
  sub?: string
  to: string
}

export function CommandPalette({ snapshot }: { snapshot: MonitorSnapshot }) {
  const navigate = useNavigate()
  const [open, setOpen] = useState(false)
  const [query, setQuery] = useState('')

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault()
        setOpen((v) => !v)
        setQuery('')
      } else if (e.key === 'Escape') {
        setOpen(false)
      }
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [])

  const items = useMemo<PaletteItem[]>(() => {
    const pages: PaletteItem[] = [
      { id: 'p-overview', group: 'Page', label: 'Overview', to: '/' },
      { id: 'p-incidents', group: 'Page', label: 'Incidents', to: '/incidents' },
      { id: 'p-findings', group: 'Page', label: 'Findings', to: '/findings' },
      { id: 'p-hygiene', group: 'Page', label: 'Cluster Hygiene', to: '/hygiene' },
      { id: 'p-workloads', group: 'Page', label: 'Workloads', to: '/workloads' },
      { id: 'p-nodes', group: 'Page', label: 'Nodes', to: '/nodes' },
      { id: 'p-network', group: 'Page', label: 'Network', to: '/network' },
      { id: 'p-storage', group: 'Page', label: 'Storage', to: '/storage' },
      { id: 'p-logs', group: 'Page', label: 'Container Logs', to: '/logs' },
      { id: 'p-topology', group: 'Page', label: 'Dependency Topology', to: '/topology' },
      { id: 'p-changes', group: 'Page', label: 'Changes & Timeline', to: '/changes' },
      { id: 'p-policies', group: 'Page', label: 'Policies & Remediation', to: '/policies' },
      { id: 'p-settings', group: 'Page', label: 'Settings', to: '/settings' },
    ]
    const incidents = snapshot.incidents.map((inc) => ({
      id: `inc-${inc.id}`,
      group: 'Incident',
      label: inc.title,
      sub: inc.namespace ?? 'cluster',
      to: `/incidents/${encodeURIComponent(inc.id)}`,
    }))
    const pods = snapshot.pods.slice(0, 60).map((pod) => ({
      id: `pod-${pod.namespace}-${pod.name}`,
      group: 'Pod',
      label: `${pod.namespace}/${pod.name}`,
      sub: pod.phase,
      to: '/logs',
    }))
    const nodes = snapshot.nodes.map((node) => ({
      id: `node-${node.name}`,
      group: 'Node',
      label: node.name,
      sub: node.ready ? 'Ready' : 'NotReady',
      to: '/nodes',
    }))
    return [...pages, ...incidents, ...pods, ...nodes]
  }, [snapshot])

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase()
    if (!q) return items.slice(0, 12)
    return items
      .filter(
        (it) =>
          it.label.toLowerCase().includes(q) ||
          it.group.toLowerCase().includes(q) ||
          (it.sub && it.sub.toLowerCase().includes(q)),
      )
      .slice(0, 16)
  }, [items, query])

  if (!open) {
    return (
      <button
        type="button"
        onClick={() => setOpen(true)}
        className="hidden sm:inline-flex items-center gap-2 px-2.5 py-1 rounded border border-zinc-300 dark:border-zinc-700 text-[11px] font-mono text-zinc-500 hover:text-zinc-900 dark:hover:text-zinc-100"
      >
        <Search className="w-3 h-3" />
        <span>Search...</span>
        <kbd className="px-1 py-0.5 rounded bg-zinc-200 dark:bg-zinc-800 text-[10px]">⌘K</kbd>
      </button>
    )
  }

  return (
    <div
      className="fixed inset-0 z-50 bg-black/50 flex items-start justify-center pt-20 px-4"
      onClick={() => setOpen(false)}
    >
      <div
        className="w-full max-w-lg rounded-md border border-zinc-300 dark:border-zinc-700 bg-white dark:bg-zinc-950 shadow-xl overflow-hidden"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center gap-2 px-3 py-2.5 border-b border-zinc-200 dark:border-zinc-800">
          <Search className="w-4 h-4 text-zinc-500" />
          <input
            autoFocus
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Jump to page, incident, pod, or node..."
            className="flex-1 bg-transparent text-xs font-mono outline-none"
          />
          <button
            type="button"
            onClick={() => setOpen(false)}
            className="text-[11px] font-mono text-zinc-500 hover:text-zinc-800 dark:hover:text-zinc-200"
          >
            ESC
          </button>
        </div>

        <div className="max-h-80 overflow-y-auto divide-y divide-zinc-100 dark:divide-zinc-900">
          {filtered.length === 0 ? (
            <div className="p-4 text-xs font-mono text-zinc-500">No matches found.</div>
          ) : (
            filtered.map((item) => (
              <button
                key={item.id}
                type="button"
                onClick={() => {
                  navigate(item.to)
                  setOpen(false)
                }}
                className="w-full text-left px-3.5 py-2 flex items-center justify-between gap-2 hover:bg-zinc-100 dark:hover:bg-zinc-900 text-xs font-mono"
              >
                <span className="truncate">
                  <span className="text-zinc-500 mr-2">[{item.group}]</span>
                  <span>{item.label}</span>
                </span>
                {item.sub && <span className="text-[11px] text-zinc-500 shrink-0">{item.sub}</span>}
              </button>
            ))
          )}
        </div>
      </div>
    </div>
  )
}
