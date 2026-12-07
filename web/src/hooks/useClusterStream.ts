import { useEffect, useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { fetchHealth, fetchResources, withAuthUrl } from '../api/client'
import { MonitorSnapshotSchema } from '../schemas/api'
import type { MonitorSnapshot } from '../types'

export const EMPTY_SNAPSHOT: MonitorSnapshot = {
  status: {
    nodes: { healthy: 0, unhealthy: 0 },
    pods: { healthy: 0, unhealthy: 0 },
    services: { healthy: 0, unhealthy: 0 },
    pvcs: { healthy: 0, unhealthy: 0 },
    activeErrors: { critical: 0, warning: 0, total: 0 },
  },
  errors: [],
  incidents: [],
  topology: { nodes: [], edges: [] },
  timeline: [],
  nodes: [],
  pods: [],
  workloads: [],
  services: [],
  ingresses: [],
  pvcs: [],
  hygiene: [],
  healthScore: 100,
  collectionHealth: [],
  stale: false,
  metricsAvailable: false,
}

export function useClusterStream() {
  const queryClient = useQueryClient()
  const [sseConnected, setSseConnected] = useState(false)

  const healthQuery = useQuery({
    queryKey: ['health'],
    queryFn: fetchHealth,
    refetchInterval: 15_000,
    retry: 1,
  })

  const snapshotQuery = useQuery({
    queryKey: ['snapshot'],
    queryFn: fetchResources,
    staleTime: 10_000,
    retry: 2,
  })

  useEffect(() => {
    const source = new EventSource(withAuthUrl('/api/events/stream'))
    source.onopen = () => setSseConnected(true)
    source.onerror = () => setSseConnected(false)

    source.addEventListener('snapshot', (ev) => {
      try {
        const raw: unknown = JSON.parse((ev as MessageEvent<string>).data)
        const parsed = MonitorSnapshotSchema.safeParse(raw)
        if (parsed.success) {
          queryClient.setQueryData(['snapshot'], parsed.data)
        }
      } catch {
        // Ignore malformed SSE payload
      }
    })

    return () => {
      source.close()
    }
  }, [queryClient])

  return {
    health: healthQuery.data ?? null,
    healthLoading: healthQuery.isLoading,
    snapshot: snapshotQuery.data ?? EMPTY_SNAPSHOT,
    snapshotLoading: snapshotQuery.isLoading,
    snapshotError: snapshotQuery.error,
    refetchSnapshot: snapshotQuery.refetch,
    sseConnected,
  }
}
