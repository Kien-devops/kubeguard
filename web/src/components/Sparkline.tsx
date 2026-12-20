export function Sparkline({
  values,
  stroke = '#0ea5e9',
  height = 24,
  width = 100,
}: {
  values: number[]
  stroke?: string
  height?: number
  width?: number
}) {
  if (values.length < 2) {
    return (
      <div
        className="text-[10px] font-mono text-zinc-400 flex items-center"
        style={{ height }}
      >
        collecting...
      </div>
    )
  }

  const min = Math.min(...values)
  const max = Math.max(...values)
  const range = max - min || 1
  const pad = 2
  const innerH = height - pad * 2

  const points = values
    .map((v, i) => {
      const x = (i / (values.length - 1)) * width
      const y = height - pad - ((v - min) / range) * innerH
      return `${x.toFixed(1)},${y.toFixed(1)}`
    })
    .join(' ')

  return (
    <svg
      viewBox={`0 0 ${width} ${height}`}
      className="w-full overflow-visible"
      style={{ height }}
      aria-hidden="true"
    >
      <polyline
        fill="none"
        stroke={stroke}
        strokeWidth="1.5"
        strokeLinejoin="round"
        strokeLinecap="round"
        points={points}
      />
    </svg>
  )
}
