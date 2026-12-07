import { createContext, useContext, useMemo, useState, type ReactNode } from 'react'
import type { MonitorSnapshot } from '../types'

interface NamespaceContextValue {
  namespace: string
  setNamespace: (ns: string) => void
  namespaces: string[]
}

const NamespaceContext = createContext<NamespaceContextValue | null>(null)

const STORAGE_KEY = 'kubeguard_global_namespace'

export function NamespaceProvider({
  snapshot,
  children,
}: {
  snapshot: MonitorSnapshot
  children: ReactNode
}) {
  const [namespace, setNamespaceState] = useState<string>(() => {
    try {
      return sessionStorage.getItem(STORAGE_KEY) || 'all'
    } catch {
      return 'all'
    }
  })

  const setNamespace = (ns: string) => {
    setNamespaceState(ns)
    try {
      sessionStorage.setItem(STORAGE_KEY, ns)
    } catch {
      // ignore storage errors
    }
  }

  const namespaces = useMemo(() => {
    const set = new Set<string>()
    for (const p of snapshot.pods) set.add(p.namespace)
    for (const w of snapshot.workloads) set.add(w.namespace)
    for (const s of snapshot.services) set.add(s.namespace)
    for (const i of snapshot.ingresses) set.add(i.namespace)
    for (const pvc of snapshot.pvcs) set.add(pvc.namespace)
    for (const n of snapshot.topology.nodes) {
      if (n.namespace) set.add(n.namespace)
    }
    return Array.from(set).sort()
  }, [snapshot])

  const effectiveNamespace =
    namespace !== 'all' && namespaces.length > 0 && !namespaces.includes(namespace)
      ? 'all'
      : namespace

  return (
    <NamespaceContext.Provider
      value={{
        namespace: effectiveNamespace,
        setNamespace,
        namespaces,
      }}
    >
      {children}
    </NamespaceContext.Provider>
  )
}

export function useNamespace(): NamespaceContextValue {
  const ctx = useContext(NamespaceContext)
  if (!ctx) {
    return {
      namespace: 'all',
      setNamespace: () => {},
      namespaces: [],
    }
  }
  return ctx
}
