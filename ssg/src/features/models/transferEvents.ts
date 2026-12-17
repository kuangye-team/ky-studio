import type { QueryClient } from '@tanstack/react-query'
import { ApiError } from '../../shared/api/client'
import { commit } from '../../shared/api/query'
import type { ModelTransfer } from './tasks'

export type TransferEvent = { instance_id: string; id: string } & (
  { task: ModelTransfer } | { status: number; error: string }
)
export type TransferSnapshot = { task: ModelTransfer; error?: never } | { task?: never; error: ApiError }

export const transferKey = (instanceId: string, id: string | null) => ['model-transfer', instanceId, id]

export function applyTransfer(client: QueryClient, event: TransferEvent) {
  const key = transferKey(event.instance_id, event.id)
  // An old connection may finish a read after the panel switched tasks or closed.
  if (!client.getQueryCache().find({ queryKey: key })?.getObserversCount()) return
  if ('task' in event && event.task.id !== event.id) return
  commit<TransferSnapshot>(client, key, 'task' in event
    ? { task: event.task }
    : { error: new ApiError(event.error, event.status) })
}
