import { QueryClient, type QueryKey, type Updater } from '@tanstack/react-query'
import { api, message } from './client'

export function createClient() {
  return new QueryClient({
    defaultOptions: {
      // The workspace and local engines remain reachable without internet access.
      queries: { retry: false, networkMode: 'always', refetchOnWindowFocus: false, refetchOnReconnect: false },
      mutations: { retry: false, networkMode: 'always', gcTime: 0 },
    },
  })
}

export function resource<T>(queryKey: QueryKey, path: string) {
  return { queryKey, queryFn: ({ signal }: { signal: AbortSignal }) => api<T>(path, { signal }) }
}

export const queryError = (error: unknown) => error ? message(error) : ''

// A stream snapshot can arrive while an HTTP read is waiting for other instances.
export async function protectRead<T>(client: QueryClient, key: QueryKey, read: () => Promise<T>): Promise<T> {
  const revision = client.getQueryState(key)?.dataUpdateCount
  const newer = () => {
    const state = client.getQueryState<T>(key)
    if (state && state.dataUpdateCount !== revision) return state.data
  }
  try {
    const result = await read()
    return newer() ?? result
  } catch (error) {
    const current = newer()
    if (current !== undefined) return current
    throw error
  }
}

// Stop older reads before applying a confirmed server change to the latest cache.
export function commit<T>(client: QueryClient, queryKey: QueryKey, update: Updater<T | undefined, T>) {
  void client.cancelQueries({ queryKey, exact: true })
  client.setQueryData<T>(queryKey, update)
}
