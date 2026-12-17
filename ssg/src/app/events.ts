import { useContext, useEffect } from 'react'
import { useQueryClient, type QueryClient } from '@tanstack/react-query'
import { LiveContext } from '../shared/api/live'
import { engineKey, instanceKey, registry, setupKey } from '../features/instances/keys'
import type { Engine, InstanceList, Progress } from '../features/instances/types'
import type { Activity } from '../features/jobs/queries'
import { applyTransfer } from '../features/models/transferEvents'

type StatusSnapshot = { statuses: Record<string, Engine>; errors: Record<string, string> }

export function workspaceScope(list: InstanceList, all: boolean) {
  const watched = list.instances.filter(item => all || item.id === list.active_id)
  return JSON.stringify([list.active_id, watched.map(instanceKey)])
}

export function applyStatus(client: QueryClient, list: InstanceList, snapshot: StatusSnapshot) {
  for (const instance of list.instances) {
    const engine = snapshot.statuses[instance.id]
    const error = snapshot.errors[instance.id]
    if (engine?.instance_id === instance.id) {
      client.setQueryData(engineKey(instance), engine)
    } else if (error) {
      const key = engineKey(instance)
      void client.cancelQueries({ queryKey: key, exact: true })
      const query = client.getQueryCache().find({ queryKey: key })
      if (query) query.setState({
        status: 'error', error: new Error(error),
        errorUpdatedAt: Date.now(), errorUpdateCount: query.state.errorUpdateCount + 1,
      })
    }
  }
}

export function applyActivity(client: QueryClient, next: Activity) {
  const last = client.getQueryData<Activity>(['activity'])
  if (last && (last.revision > next.revision || last.assets_revision > next.assets_revision)) return
  client.setQueryData(['activity'], next)
}

// Subscriptions are scoped to the signed-in client and only the panels that are open.
export function useWorkspaceEvents(list: InstanceList | null, all: boolean) {
  const client = useQueryClient()
  const { topics, setOnline } = useContext(LiveContext)!
  const scope = list && workspaceScope(list, all)
  const params = new URLSearchParams()
  if (all) params.set('all', 'true')
  if (topics.setup) params.set('setup', topics.setup.instance)
  if (topics.transfer?.id) {
    params.set('transfer_instance', topics.transfer.instance)
    params.set('transfer', topics.transfer.id)
  }
  const url = '/api/events' + (params.size ? '?' + params : '')

  useEffect(() => {
    setOnline(false)
    if (!scope || typeof EventSource === 'undefined') return
    return observeWorkspace(client, url, setOnline)
  }, [client, scope, setOnline, url])
}

export function observeWorkspace(client: QueryClient, url: string, setOnline: (online: boolean) => void) {
  const instances = client.getQueryData<InstanceList>(registry)!
  let source: EventSource | undefined
  let timer: ReturnType<typeof setTimeout>
  let retry = 3000
  let connected = false
  function close() {
    clearTimeout(timer)
    source?.close()
    source = undefined
  }
  function failed() {
    close()
    setOnline(false)
    // EventSource hides 401s. A normal API read also runs the session-expiry handler.
    if (connected) void client.invalidateQueries({ queryKey: registry })
    connected = false
    timer = setTimeout(open, retry)
    retry = Math.min(retry * 2, 30_000)
  }
  function open() {
    if (document.hidden) return
    let stream: EventSource
    try {
      stream = new EventSource(url)
    } catch {
      failed()
      return
    }
    source = stream
    // A proxy may accept a connection but buffer events. Keep HTTP until a heartbeat arrives.
    timer = setTimeout(failed, 10_000)
    stream.addEventListener('ping', () => {
      if (source !== stream) return
      clearTimeout(timer)
      timer = setTimeout(failed, 35_000)
      connected = true
      retry = 3000
      setOnline(true)
    })
    stream.onerror = () => { if (source === stream) failed() }
    stream.addEventListener('unavailable', stream.onerror)
    function on<T>(name: string, apply: (value: T) => void) {
      stream.addEventListener(name, event => {
        if (source !== stream) return
        try {
          apply(JSON.parse((event as MessageEvent).data))
        } catch {
          failed()
        }
      })
    }
    on<InstanceList>('instances', next => client.setQueryData(registry, next))
    on<Activity>('activity', next => applyActivity(client, next))
    on<StatusSnapshot>('status', snapshot => applyStatus(client, instances, snapshot))
    on<{ instance_id: string; progress: Progress }>('setup', next => {
      const item = instances.instances.find(instance => instance.id === next.instance_id)
      if (item) client.setQueryData(setupKey(item), next.progress)
    })
    on<Parameters<typeof applyTransfer>[1]>('transfer', next => applyTransfer(client, next))
  }
  function visibility() {
    close()
    setOnline(false)
    connected = false
    if (!document.hidden) timer = setTimeout(open, 0)
  }
  // Let child panels register their subscription before opening the connection.
  timer = setTimeout(open, 0)
  document.addEventListener('visibilitychange', visibility)
  return () => {
    document.removeEventListener('visibilitychange', visibility)
    close()
  }
}
