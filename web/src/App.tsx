import { BrowserRouter, Route, Routes } from 'react-router-dom'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { AppShell } from './components/AppShell'
import { ErrorBoundary } from './components/ErrorBoundary'
import { ToastProvider } from './components/ToastProvider'
import { FindingsPage } from './features/findings/FindingsPage'
import { HygienePage } from './features/hygiene/HygienePage'
import { IncidentDetailPage } from './features/incidents/IncidentDetailPage'
import { IncidentsListPage } from './features/incidents/IncidentsListPage'
import { LogsPage } from './features/logs/LogsPage'
import { NetworkPage } from './features/resources/NetworkPage'
import { NodesPage } from './features/resources/NodesPage'
import { OverviewPage } from './features/resources/OverviewPage'
import { StoragePage } from './features/resources/StoragePage'
import { WorkloadsPage } from './features/resources/WorkloadsPage'
import { PoliciesPage } from './features/settings/PoliciesPage'
import { SettingsPage } from './features/settings/SettingsPage'
import { ChangesPage } from './features/timeline/ChangesPage'
import { TopologyPage } from './features/topology/TopologyPage'
import { useClusterStream } from './hooks/useClusterStream'
import { NamespaceProvider } from './hooks/useNamespace'
import { useTheme } from './hooks/useTheme'

const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      refetchOnWindowFocus: false,
    },
  },
})

function ConsoleRoutes() {
  const { theme, toggleTheme } = useTheme()
  const {
    health,
    snapshot,
    snapshotLoading,
    snapshotError,
    refetchSnapshot,
    sseConnected,
  } = useClusterStream()

  return (
    <NamespaceProvider snapshot={snapshot}>
      <AppShell
        health={health}
        snapshot={snapshot}
        sseConnected={sseConnected}
        theme={theme}
        onToggleTheme={toggleTheme}
      >
      <Routes>
        <Route
          path="/"
          element={
            <OverviewPage
              snapshot={snapshot}
              loading={snapshotLoading}
              error={snapshotError instanceof Error ? snapshotError : null}
              onRetry={() => refetchSnapshot()}
            />
          }
        />
        <Route
          path="/incidents"
          element={
            <IncidentsListPage
              incidents={snapshot.incidents}
              loading={snapshotLoading}
              error={snapshotError instanceof Error ? snapshotError : null}
              onRetry={() => refetchSnapshot()}
            />
          }
        />
        <Route
          path="/incidents/:id"
          element={<IncidentDetailPage snapshot={snapshot} />}
        />
        <Route
          path="/findings"
          element={
            <FindingsPage
              errors={snapshot.errors}
              loading={snapshotLoading}
              error={snapshotError instanceof Error ? snapshotError : null}
              onRetry={() => refetchSnapshot()}
            />
          }
        />
        <Route path="/workloads" element={<WorkloadsPage snapshot={snapshot} />} />
        <Route path="/hygiene" element={<HygienePage snapshot={snapshot} />} />
        <Route path="/nodes" element={<NodesPage snapshot={snapshot} />} />
        <Route path="/network" element={<NetworkPage snapshot={snapshot} />} />
        <Route path="/storage" element={<StoragePage snapshot={snapshot} />} />
        <Route path="/logs" element={<LogsPage snapshot={snapshot} />} />
        <Route path="/topology" element={<TopologyPage snapshot={snapshot} />} />
        <Route path="/changes" element={<ChangesPage snapshot={snapshot} />} />
        <Route path="/policies" element={<PoliciesPage />} />
        <Route
          path="/settings"
          element={
            <SettingsPage
              health={health}
              snapshot={snapshot}
              theme={theme}
              onToggleTheme={toggleTheme}
            />
          }
        />
      </Routes>
      </AppShell>
    </NamespaceProvider>
  )
}

export default function App() {
  return (
    <ErrorBoundary>
      <QueryClientProvider client={queryClient}>
        <ToastProvider>
          <BrowserRouter>
            <ConsoleRoutes />
          </BrowserRouter>
        </ToastProvider>
      </QueryClientProvider>
    </ErrorBoundary>
  )
}
