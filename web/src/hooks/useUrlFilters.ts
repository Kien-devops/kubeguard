import { useSearchParams } from 'react-router-dom'

export function useUrlFilters<T extends Record<string, string>>(defaults: T) {
  const [searchParams, setSearchParams] = useSearchParams()

  const values = { ...defaults }
  for (const key of Object.keys(defaults) as Array<keyof T>) {
    const param = searchParams.get(String(key))
    if (param !== null) {
      values[key] = param as T[keyof T]
    }
  }

  const setFilter = (key: keyof T, value: string) => {
    const next = new URLSearchParams(searchParams)
    if (!value || value === defaults[key]) {
      next.delete(String(key))
    } else {
      next.set(String(key), value)
    }
    setSearchParams(next, { replace: true })
  }

  const resetFilters = () => {
    setSearchParams(new URLSearchParams(), { replace: true })
  }

  return { values, setFilter, resetFilters }
}
