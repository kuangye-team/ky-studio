import { skipToken, useQuery } from '@tanstack/react-query'
import { api } from '../../shared/api/client'
import { useLiveTopic } from '../../shared/api/live'
import { transferKey, type TransferSnapshot } from './transferEvents'

export interface ModelTransfer {
  id: string
  kind: 'download' | 'install' | 'upload'
  status: 'queued' | 'running' | 'stopping' | 'stopped' | 'failed' | 'completed'
  phase: 'testing' | 'download' | 'extract' | 'upload' | 'install' | 'publish'
  actions: ('stop' | 'retry' | 'discard')[]
  received: number
  total: number | null
  error: string | null
}

export function isTransferring(task?: ModelTransfer | null) {
  return !!task && ['queued', 'running', 'stopping'].includes(task.status)
}

export function isMissingTransfer(error: unknown) {
  return error instanceof Error && 'status' in error && error.status === 404
}

export function transferPollInterval(task: ModelTransfer | undefined, error: Error | null) {
  if (error) return isMissingTransfer(error) ? false : 5000
  return isTransferring(task) ? 1800 : false
}

export function transferPath(instanceId: string, id: string) {
  return '/instances/' + encodeURIComponent(instanceId) + '/model-files/transfers/' + encodeURIComponent(id)
}

export function useModelTransfer(instanceId: string, id: string | null) {
  const live = useLiveTopic('transfer', instanceId, id)
  const { data, error } = useQuery<TransferSnapshot>({
    queryKey: transferKey(instanceId, id),
    queryFn: id && !live
      ? async ({ signal }) => ({ task: await api<ModelTransfer>(transferPath(instanceId, id), { signal }) })
      : skipToken,
    gcTime: 0,
    refetchInterval: ({ state }) => transferPollInterval(state.data?.task, state.error ?? state.data?.error ?? null),
  })
  return { data: data?.task, error: error ?? data?.error }
}
