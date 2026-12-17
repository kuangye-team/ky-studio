import type { QueryClient } from '@tanstack/react-query'
import { api } from '../../shared/api/client'
import { protectRead } from '../../shared/api/query'
import { engineKey } from './keys'
import type { Engine, Instance } from './types'

interface Snapshot {
  statuses: Record<string, Engine>
  errors: Record<string, string>
  pending: string[]
}

interface Read {
  id: string
  signal: AbortSignal
}

// Keep one cache entry per instance, but share the request for reads scheduled together.
const batches = new WeakMap<QueryClient, { reads: Read[]; result: Promise<Snapshot> }>()

function single({ id, signal }: Read, refresh = false) {
  return api<Engine>('/instances/' + encodeURIComponent(id) + '/status?refresh=' + refresh, { signal })
}

async function fetchBatch(reads: Read[]): Promise<Snapshot> {
  const active = reads.filter(read => !read.signal.aborted)
  const ids = [...new Set(active.map(read => read.id))]
  if (!ids.length) return { statuses: {}, errors: {}, pending: [] }
  if (active.length === 1) {
    return { statuses: { [ids[0]]: await single(active[0]) }, errors: {}, pending: [] }
  }

  const controller = new AbortController()
  function cancel() {
    if (active.every(read => read.signal.aborted)) controller.abort()
  }
  for (const read of active) read.signal.addEventListener('abort', cancel)
  try {
    const path = '/instances/statuses?ids=' + ids.map(encodeURIComponent).join(',')
    return await api<Snapshot>(path, { signal: controller.signal })
  } finally {
    for (const read of active) read.signal.removeEventListener('abort', cancel)
  }
}

function enqueue(client: QueryClient, read: Read) {
  let batch = batches.get(client)
  if (!batch) {
    const reads: Read[] = []
    const result = new Promise<void>(resolve => setTimeout(resolve, 0)).then(() => {
      batches.delete(client)
      return fetchBatch(reads)
    })
    batch = { reads, result }
    batches.set(client, batch)
  }
  batch.reads.push(read)
  return batch.result
}

export async function readStatus(
  client: QueryClient, instance: Instance, signal: AbortSignal, refresh = false, streaming?: () => boolean,
) {
  const key = engineKey(instance)
  const read = { id: instance.id, signal }
  if (!refresh) {
    const status = await protectRead<Engine | undefined>(client, key, async () => {
      const result = await enqueue(client, read)
      signal.throwIfAborted()
      if (result.pending.includes(instance.id)) return
      if (result.statuses[instance.id]) return result.statuses[instance.id]
      throw new Error(result.errors[instance.id] || 'Cannot connect')
    })
    if (status) return status
    // The server finishes slow probes independently and publishes each result.
    // A null entry keeps the card in its connecting state until then.
    if (streaming?.()) return client.getQueryData<Engine>(key) ?? null
  }
  return protectRead(client, key, () => single(read, refresh))
}

export function statusInterval(watch: 'active' | 'other' | false, engine?: Engine | null) {
  if (!watch) return false
  if (engine === null || engine?.status === 'starting') return 2500
  return watch === 'active' ? 6000 : 60_000
}
