import { skipToken, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useEffect, useRef } from 'react'
import { api } from '../../shared/api/client'
import type { Engine, Instance, InstanceList, Progress } from './types'
import { commit, protectRead } from '../../shared/api/query'
import { useLive, useLiveTopic } from '../../shared/api/live'
import { engineKey, registry, setupKey } from './keys'
import { readStatus, statusInterval } from './status'

export function useInstances() {
  const client = useQueryClient()
  const live = useLive()
  const query = useQuery({
    queryKey: registry,
    queryFn: ({ signal }) => protectRead(client, registry, () => api<InstanceList>('/instances', { signal })),
    refetchOnWindowFocus: !live, refetchInterval: live ? false : 30_000,
  })
  function updateInstances(next: InstanceList) {
    commit(client, registry, next)
  }
  const activation = useMutation({
    mutationFn: (id: string) => api<InstanceList>('/instances/' + encodeURIComponent(id) + '/activate', { method: 'POST' }),
    onSuccess: updateInstances,
  })
  return { query, updateInstances, activation }
}

export function useEngineStatus(instance: Instance | undefined, watch: 'active' | 'other' | false) {
  const client = useQueryClient()
  const live = useLive()
  // The first heartbeat often arrives while the initial batch is in flight.
  const streaming = useRef(live)
  useEffect(() => { streaming.current = live }, [live])
  const key = engineKey(instance)
  const query = useQuery({
    queryKey: key,
    queryFn: instance ? ({ signal }) => readStatus(client, instance, signal, false, () => streaming.current) : skipToken,
    enabled: !!instance && !!watch,
    staleTime: q => statusInterval(watch, q.state.data) || 0,
    refetchOnWindowFocus: !live && !!watch,
    refetchInterval: q => !live && statusInterval(watch, q.state.data),
  })
  function refresh() {
    if (!instance) return
    void client.cancelQueries({ queryKey: key, exact: true })
    return client.prefetchQuery({
      queryKey: key,
      queryFn: ({ signal }) => readStatus(client, instance, signal, true),
    })
  }
  return { query, refresh, update: (next: Engine) => commit(client, key, next) }
}

export function useSetup(instance: Instance) {
  const client = useQueryClient()
  const live = useLiveTopic('setup', instance.id)
  const key = setupKey(instance)
  const url = '/instances/' + encodeURIComponent(instance.id) + '/setup'
  const progress = useQuery({
    queryKey: key,
    queryFn: ({ signal }) => protectRead(client, key, () => api<Progress>(url, { signal })),
    staleTime: 1000, gcTime: 0,
    refetchInterval: ({ state: { data, error } }) =>
      !live && (data?.state === 'install' || data?.state === 'check') ? (error ? 2500 : 1100) : false,
  })
  const action = useMutation({
    mutationFn: async (name: string) => {
      // A fast check may finish and publish its result before the POST returns.
      const revision = client.getQueryState(key)?.dataUpdateCount
      const next = await api<Progress>(url + '/' + name, { method: 'POST' })
      const current = client.getQueryState<Progress>(key)
      if (!live || current?.dataUpdateCount === revision || !current?.data?.state) commit(client, key, next)
      return next
    },
  })
  return { progress, action }
}
