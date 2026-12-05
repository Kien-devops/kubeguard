import { useRef, type ReactNode } from 'react'
import { useVirtualizer } from '@tanstack/react-virtual'

export interface VirtualColumn<T> {
  key: string
  header: string
  widthClass?: string
  render: (item: T) => ReactNode
}

interface VirtualTableProps<T> {
  items: T[]
  columns: VirtualColumn<T>[]
  rowKey: (item: T, index: number) => string
  rowHeight?: number
  maxHeightClass?: string
  onRowClick?: (item: T) => void
}

export function VirtualTable<T>({
  items,
  columns,
  rowKey,
  rowHeight = 44,
  maxHeightClass = 'h-[520px]',
  onRowClick,
}: VirtualTableProps<T>) {
  const parentRef = useRef<HTMLDivElement>(null)
  const virtualizer = useVirtualizer({
    count: items.length,
    getScrollElement: () => parentRef.current,
    estimateSize: () => rowHeight,
    overscan: 8,
  })

  const virtualRows = virtualizer.getVirtualItems()
  const totalHeight = virtualizer.getTotalSize()

  return (
    <div className="rounded border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/60 overflow-hidden">
      <div className="grid grid-flow-col auto-cols-fr border-b border-zinc-200 dark:border-zinc-800 bg-zinc-50 dark:bg-zinc-900 px-3 py-2 text-[11px] font-mono uppercase tracking-wider text-zinc-500 dark:text-zinc-400">
        {columns.map((col) => (
          <div key={col.key} className={col.widthClass ?? ''}>
            {col.header}
          </div>
        ))}
      </div>
      <div ref={parentRef} className={`${maxHeightClass} overflow-auto`}>
        <div style={{ height: `${totalHeight}px`, position: 'relative', width: '100%' }}>
          {virtualRows.map((vRow) => {
            const item = items[vRow.index]
            return (
              <div
                key={rowKey(item, vRow.index)}
                onClick={onRowClick ? () => onRowClick(item) : undefined}
                style={{
                  position: 'absolute',
                  top: 0,
                  left: 0,
                  width: '100%',
                  height: `${vRow.size}px`,
                  transform: `translateY(${vRow.start}px)`,
                }}
                className={`grid grid-flow-col auto-cols-fr items-center px-3 border-b border-zinc-100 dark:border-zinc-800/70 text-xs ${
                  onRowClick
                    ? 'cursor-pointer hover:bg-zinc-50 dark:hover:bg-zinc-800/50'
                    : ''
                }`}
              >
                {columns.map((col) => (
                  <div key={col.key} className={`truncate pr-2 ${col.widthClass ?? ''}`}>
                    {col.render(item)}
                  </div>
                ))}
              </div>
            )
          })}
        </div>
      </div>
    </div>
  )
}
