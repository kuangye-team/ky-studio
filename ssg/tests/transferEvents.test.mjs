import assert from 'node:assert/strict'
import test from 'node:test'
import { QueryClient, QueryObserver } from '@tanstack/react-query'
import { load } from './load.mjs'

const { applyTransfer, transferKey } = await load('features/models/transferEvents')

test('transfer events only update the observed task on the matching instance', () => {
  const client = new QueryClient()
  const key = transferKey('local', 'a')
  const observer = new QueryObserver(client, { queryKey: key, enabled: false })
  const unsubscribe = observer.subscribe(() => {})
  const task = { id: 'a', status: 'running', received: 10 }
  const event = { instance_id: 'local', id: task.id, task }
  applyTransfer(client, { ...event, instance_id: 'remote' })
  applyTransfer(client, { ...event, task: { ...task, id: 'other' } })
  assert.equal(client.getQueryCache().getAll().length, 1)
  assert.equal(client.getQueryData(key), undefined)
  applyTransfer(client, event)
  assert.deepEqual(client.getQueryData(key), { task })
  unsubscribe()
  applyTransfer(client, { ...event, task: { ...task, received: 20 } })
  assert.deepEqual(client.getQueryData(key), { task })
  client.clear()
})

test('transfer snapshots supersede fallback reads and report missing tasks', async () => {
  const client = new QueryClient()
  const key = transferKey('remote', 'a')
  const pending = Promise.withResolvers()
  let signal
  const observer = new QueryObserver(client, {
    queryKey: key,
    queryFn: context => {
      signal = context.signal
      return pending.promise
    },
  })
  const unsubscribe = observer.subscribe(() => {})
  const event = { instance_id: 'remote', id: 'a' }
  applyTransfer(client, { ...event, status: 503, error: 'Offline' })
  pending.resolve({ task: { id: 'a', status: 'running' } })
  await pending.promise
  assert.ok(signal.aborted)
  assert.equal(client.getQueryData(key).error.status, 503)
  const task = { id: 'a', status: 'stopping' }
  applyTransfer(client, { ...event, task })
  assert.deepEqual(client.getQueryData(key), { task })
  applyTransfer(client, { ...event, status: 404, error: 'Removed' })
  assert.equal(client.getQueryData(key).error.status, 404)
  unsubscribe()
  client.clear()
})
