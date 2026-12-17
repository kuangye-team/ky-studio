/// <reference types="vite/client" />
import { listen } from '@tauri-apps/api/event'
import { useEffect, useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { version as packageVersion } from '../../../package.json'
import { api, ApiError, post } from '../../shared/api/client'
import { commit } from '../../shared/api/query'

interface UpdateState {
  version: string
  enabled: boolean
  automatic: boolean
  status: 'idle' | 'checking' | 'current' | 'available' | 'downloading' | 'installing' | 'error'
  available_version: string | null
  deploymentId?: string
  progress: number | null
  downloaded: number
}
type Command = { action: 'check' } | { action: 'install'; version: string } | { action: 'auto'; enabled: boolean }
const key = ['app-update']
const endpoint = '/desktop/update'
const version = import.meta.env.VITE_RELEASE_VERSION || packageVersion

export function deploymentChanged(build: { version: string; entry?: string; style?: string }, paths: string[]) {
  return build.version !== version || [build.entry, build.style].some(path => path && !paths.includes(path))
}

export async function webUpdate(signal: AbortSignal): Promise<UpdateState> {
  const response = await fetch('/version.json', { cache: 'no-store', signal })
  if (!response.ok) throw new Error('Could not read the workspace version.')
  const build = await response.json()
  if (typeof build?.version !== 'string' || !build.version) throw new Error('Missing workspace version.')
  const assets = document.querySelectorAll<HTMLScriptElement | HTMLLinkElement>('script[src], link[rel="stylesheet"][href]')
  const paths = Array.from(assets, asset => new URL('src' in asset ? asset.src : asset.href).pathname)
  const current = { version, enabled: true, automatic: true, progress: null, downloaded: 0 }
  // Reload a new deployment even if the workspace server has no internet connection.
  if (deploymentChanged(build, paths)) {
    return {
      ...current, status: 'available', available_version: build.version,
      deploymentId: [build.entry, build.style].filter(Boolean).join(' ') || build.version,
    }
  }
  const latest = await api<{ version: string }>('/latest', { signal, cache: 'no-store' })
  const release = /^v?(\d+\.\d+\.\d+)$/.exec(latest.version)?.[1]
  if (!release) throw new Error('Missing release version.')
  const newer = release.localeCompare(version, 'en', { numeric: true }) > 0
  return {
    ...current, status: newer ? 'available' : 'current', available_version: newer ? release : null,
  }
}

export function useUpdates() {
  const desktop = Boolean(window.__SKIFF_DESKTOP__)
  const client = useQueryClient()
  const [dialog, setDialog] = useState<'update' | 'busy' | 'failed' | null>(null)
  const state = useQuery({
    queryKey: key,
    queryFn: ({ signal }) => desktop
      ? api<UpdateState>(endpoint, { signal, cache: 'no-store' })
      : webUpdate(signal),
    staleTime: desktop ? 0 : 60_000,
    refetchOnWindowFocus: true,
    // Startup checks and background downloads run independently of this view.
    refetchInterval: ({ state: { data } }) => {
      if (!desktop) return 10 * 60_000
      if (data && !data.enabled) return false
      if (data?.status === 'downloading') return 400
      return data?.status === 'checking' || data?.status === 'installing' ? 800 : 6000
    },
  })
  const command = useMutation({
    mutationFn: (command: Command) => api<UpdateState>(endpoint, post(command)),
    onSuccess: next => commit(client, key, next),
    onError: () => { void state.refetch() },
  })
  const { mutate } = command
  const { refetch } = state
  useEffect(() => {
    if (!desktop) return
    const listening = listen<'check' | 'busy' | 'failed' | 'changed'>('desktop-update', ({ payload }) => {
      if (payload === 'check') {
        mutate({ action: 'check' })
        setDialog('update')
      } else {
        void refetch()
        if (payload !== 'changed') setDialog(payload)
      }
    }).catch(error => console.error('Could not listen for update requests', error))
    return () => { void listening.then(unlisten => unlisten?.()) }
  }, [desktop, mutate, refetch])

  const data = state.data
  const available = data?.status === 'available' ? data.available_version : null
  const checking = data?.status === 'checking' || (command.isPending && command.variables.action === 'check')
    || (!desktop && state.isFetching && state.isFetched)
  const installing = data?.status === 'downloading' || data?.status === 'installing'
  return {
    desktop, data, version: desktop ? data?.version : version, available,
    downloadOnly: !desktop && !!available && !data?.deploymentId,
    notificationId: available && (data?.deploymentId ?? available),
    checking, installing, pending: command.isPending || checking || installing,
    failed: state.isError || data?.status === 'error',
    commandError: command.error instanceof ApiError && command.error.status === 409
      ? 'Wait for active jobs to finish before updating.'
      : command.isError ? 'Could not complete the request. Please try again.' : '',
    check: () => {
      if (desktop && data?.enabled) command.mutate({ action: 'check' })
      else void state.refetch()
    },
    dialog,
    dismiss: () => setDialog(null),
    requestInstall: () => {
      command.reset()
      setDialog('update')
    },
    install: () => {
      if (dialog !== 'update' || !available || command.isPending || checking || state.isError) return
      if (desktop) command.mutate({ action: 'install', version: available })
      else if (data?.deploymentId) window.location.reload()
    },
    setAutomatic: (enabled: boolean) => command.mutate({ action: 'auto', enabled }),
  }
}

export type Updates = ReturnType<typeof useUpdates>
