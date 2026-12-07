/**
 * Parse Kubernetes CPU quantity strings into millicores (m).
 * Examples: "500m" -> 500, "2" -> 2000, "250000000n" -> 250
 */
export function parseCpuMillicores(raw?: string): number | null {
  if (!raw) return null
  const s = raw.trim()
  if (!s) return null
  if (s.endsWith('n')) {
    const val = Number.parseFloat(s.slice(0, -1))
    return Number.isFinite(val) ? val / 1_000_000 : null
  }
  if (s.endsWith('u')) {
    const val = Number.parseFloat(s.slice(0, -1))
    return Number.isFinite(val) ? val / 1_000 : null
  }
  if (s.endsWith('m')) {
    const val = Number.parseFloat(s.slice(0, -1))
    return Number.isFinite(val) ? val : null
  }
  const val = Number.parseFloat(s)
  return Number.isFinite(val) ? val * 1000 : null
}

/**
 * Parse Kubernetes memory quantity strings into bytes.
 * Examples: "512Mi", "4Gi", "8192Ki", "1000M"
 */
export function parseMemoryBytes(raw?: string): number | null {
  if (!raw) return null
  const s = raw.trim()
  if (!s) return null

  const match = /^([0-9]+(?:\.[0-9]+)?)([a-zA-Z]*)$/.exec(s)
  if (!match) return null
  const num = Number.parseFloat(match[1])
  if (!Number.isFinite(num)) return null
  const unit = match[2]

  const multipliers: Record<string, number> = {
    '': 1,
    Ki: 1024,
    Mi: 1024 ** 2,
    Gi: 1024 ** 3,
    Ti: 1024 ** 4,
    K: 1000,
    k: 1000,
    M: 1000 ** 2,
    G: 1000 ** 3,
    T: 1000 ** 4,
  }
  const mult = multipliers[unit]
  return mult !== undefined ? num * mult : null
}

export function calcPercent(used: number | null, total: number | null): number | null {
  if (used === null || total === null || total <= 0) return null
  return Math.min(100, Math.max(0, Math.round((used / total) * 100)))
}

export function formatBytesShort(bytes: number | null): string {
  if (bytes === null) return 'n/a'
  const gib = bytes / 1024 ** 3
  if (gib >= 1) return `${gib.toFixed(1)}Gi`
  const mib = bytes / 1024 ** 2
  if (mib >= 1) return `${Math.round(mib)}Mi`
  return `${Math.round(bytes / 1024)}Ki`
}
