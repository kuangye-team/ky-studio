import {
  useMutation, useQueries, useQuery, useQueryClient, type QueryClient, type UseQueryResult,
} from '@tanstack/react-query'
import { useEffect, useState } from 'react'
import { api, ApiError } from '../../shared/api/client'
import { commit, resource } from '../../shared/api/query'
import type { Asset } from './types'

type Filters = {
  kind?: Asset['kind'] | 'all'
  origin?: Asset['origin'] | 'all'
  q?: string
  offset?: number
  limit?: number
  excludeIds?: readonly string[]
}
type AssetPage = { items: Asset[]; total: number; next_offset: number | null }
const pages = ['assets', 'pages']
const detail = (id: string) => ['assets', 'item', id]

export function assetPage({ kind, origin, q, offset = 0, limit = 30, excludeIds }: Filters) {
  const params = new URLSearchParams({ limit: String(limit), offset: String(offset) })
  if (kind && kind !== 'all') params.set('kind', kind)
  if (origin && origin !== 'all') params.set('origin', origin)
  if (q?.trim()) params.set('q', q.trim())
  if (excludeIds?.length) params.set('exclude', [...new Set(excludeIds)].sort().join(','))
  return resource<AssetPage>([...pages, params.toString()], '/assets?' + params)
}

export function useAssets(filters: Filters = {}, enabled = true) {
  const search = filters.q?.trim() ?? ''
  const [settled, setSettled] = useState(search)
  useEffect(() => {
    if (!search) {
      setSettled('')
      return
    }
    const timer = setTimeout(() => setSettled(search), 200)
    return () => clearTimeout(timer)
  }, [search])
  return useQuery({
    ...assetPage(filters),
    enabled: enabled && (!search || search === settled),
    refetchOnWindowFocus: true,
    gcTime: 60_000,
  })
}

function assetDetail(id: string) {
  return {
    queryKey: detail(id),
    queryFn: async ({ signal }: { signal: AbortSignal }) => {
      try {
        return await api<Asset>('/assets/' + encodeURIComponent(id), { signal })
      } catch (error) {
        // A deleted reference stays in the draft, where the user can replace it.
        if (error instanceof ApiError && error.status === 404) return null
        throw error
      }
    },
    staleTime: 30_000,
  }
}

export function useAsset(id = '') {
  return useQuery({ ...assetDetail(id), enabled: !!id })
}

function combineAssets(results: UseQueryResult<Asset | null>[]) {
  return {
    data: results.flatMap(result => result.data ?? []),
    isPending: results.some(result => result.isPending),
    error: results.find(result => result.error)?.error ?? null,
  }
}

export function useAssetsByIds(ids: readonly string[]) {
  const unique = [...new Set(ids.filter(Boolean))]
  return useQueries({ queries: unique.map(assetDetail), combine: combineAssets })
}

function invalidate(client: QueryClient, queryKey: string[]) {
  // A write changes page boundaries. Re-read only mounted queries, even on the first load.
  void client.cancelQueries({ queryKey })
  void client.invalidateQueries({ queryKey })
}

export function refreshAssets(client: QueryClient) {
  invalidate(client, ['assets'])
}

export function addAsset(client: QueryClient, asset: Asset) {
  commit(client, detail(asset.id), asset)
  invalidate(client, pages)
}

export function removeAsset(client: QueryClient, id: string) {
  commit<Asset | null>(client, detail(id), null)
  invalidate(client, pages)
}

function upload(file: File) {
  const body = new FormData()
  body.append('file', file)
  return api<Asset>('/assets', { method: 'POST', body })
}

export function useUploadAsset() {
  const client = useQueryClient()
  return useMutation({ mutationFn: upload, onSuccess: asset => addAsset(client, asset) }).mutateAsync
}

export function useDeleteAsset() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (id: string) => api<void>('/assets/' + encodeURIComponent(id), { method: 'DELETE' }),
    onSuccess: (_, id) => removeAsset(client, id),
  }).mutateAsync
}
