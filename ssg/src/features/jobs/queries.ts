import { useEffect, useRef } from 'react'
import { useMutation, useQuery, useQueryClient, type QueryClient } from '@tanstack/react-query'
import { isActiveJob } from './status'
import type { Job, JobPayload, JobSummary } from './types'
import type { LicenseInfo } from '../licenses/terms'
import type { Mode } from '../creation/types'
import { refreshAssets } from '../assets/queries'
import { api, post } from '../../shared/api/client'
import { commit, protectRead, resource } from '../../shared/api/query'
import { useLive } from '../../shared/api/live'

export type Activity = {
  revision: number
  assets_revision: number
  active: boolean
  current: { id: string; mode: Mode; instance_id: string | null }[]
  progress: Record<string, Job['step_progress']>
}
type JobPage = { items: JobSummary[]; next_offset: number | null; total: number }
type Filters = { offset: number; limit: number; status?: string; category?: string; mode?: Mode; q?: string; with_outputs?: boolean }

const activity = {
  queryKey: ['activity'],
  queryFn: ({ client, signal }: { client: QueryClient; signal: AbortSignal }) =>
    protectRead(client, ['activity'], () => api<Activity>('/jobs/activity', { signal })),
}
const detailKey = (id: string) => ['jobs', 'detail', id]

export function refreshActivity(client: QueryClient, last: Activity, next: Activity) {
  if (last.revision !== next.revision) {
    // A change may arrive before the first page has resolved.
    void client.cancelQueries({ queryKey: ['jobs'] })
    void client.invalidateQueries({ queryKey: ['jobs'] })
  }
  if (last.assets_revision !== next.assets_revision) refreshAssets(client)
}

export function useJobActivity() {
  const client = useQueryClient()
  const live = useLive()
  const query = useQuery({
    ...activity,
    refetchOnWindowFocus: !live,
    refetchInterval: q => live ? false : q.state.data?.active ? 2000 : 30_000,
  })
  const previous = useRef(query.data)
  useEffect(() => {
    if (!query.data) return
    const last = previous.current
    previous.current = query.data
    if (last) refreshActivity(client, last, query.data)
  }, [client, query.data])
  return query
}

export function jobListPath(filters: Filters) {
  const params = new URLSearchParams()
  for (const [key, value] of Object.entries(filters)) {
    if (value !== undefined && value !== '' && !(value === 'all' && (key === 'status' || key === 'category'))) {
      params.set(key, String(value))
    }
  }
  return '/jobs?' + params
}

export function useJobs(filters: Filters, enabled = true) {
  const path = jobListPath(filters)
  return useQuery({ ...resource<JobPage>(['jobs', 'page', path], path), enabled, staleTime: 30_000, gcTime: 60_000 })
}

export function useJob(id: string) {
  return useQuery({
    ...resource<Job>(detailKey(id), '/jobs/' + encodeURIComponent(id)),
    enabled: !!id, staleTime: 30_000, gcTime: 60_000,
  })
}

// The app shell owns updates. Reading its cached activity keeps a watched task visible
// even when it is older than the first page or has just finished.
export function usePreviewJob(mode: Mode, instanceId?: string, watchedId?: string) {
  const { data } = useQuery({ ...activity, enabled: false })
  const current = data?.current.find(job => job.mode === mode && job.instance_id === instanceId)
  const watched = useJob(watchedId ?? '').data
  const watching = watched && isActiveJob(watched)
  const running = useJob(!watching && current && current.id !== watchedId ? current.id : '').data
  const active = watching ? watched : running && isActiveJob(running) ? running : undefined
  const progress = active && data?.progress[active.id]
  return { watched, active: active && progress ? { ...active, step_progress: progress } : active }
}

export function storeJob(client: QueryClient, job: Job) {
  commit<Job>(client, detailKey(job.id), old =>
    old && (!isActiveJob(old) || old.updated_at > job.updated_at) ? old : job)
  void client.invalidateQueries({ queryKey: activity.queryKey })
}

export function removeJob(client: QueryClient, id: string) {
  client.removeQueries({ queryKey: detailKey(id), exact: true })
  void client.invalidateQueries({ queryKey: activity.queryKey })
}

type RequestBody = JobPayload & { instance_id: string }

export function validateJob(data: RequestBody) {
  return api<{ engine_checked: boolean; skipped_optional_models: string[]; license: LicenseInfo }>('/jobs/validate', post(data))
}

export function useSubmitJob() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (data: RequestBody & { reviewed_licenses: string[] }) => api<Job & { skipped_optional_models?: string[] }>('/jobs', post(data)),
    onSuccess: job => storeJob(client, job),
  }).mutateAsync
}

export function useCancelJob() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (id: string) => api<Job>('/jobs/' + encodeURIComponent(id) + '/cancel', { method: 'POST' }),
    onSuccess: job => storeJob(client, job),
  }).mutateAsync
}

export function useDeleteJob() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (id: string) => api<void>('/jobs/' + encodeURIComponent(id), { method: 'DELETE' }),
    onSuccess: (_, id) => removeJob(client, id),
  }).mutateAsync
}
