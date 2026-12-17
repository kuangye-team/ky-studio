import assert from 'node:assert/strict'
import test from 'node:test'
import { QueryClient } from '@tanstack/react-query'
import { load } from './load.mjs'

const { observeWorkspace, workspaceScope, applyActivity, applyStatus } = await load('app/events')
const { registry, engineKey, setupKey } = await load('features/instances/keys')
const instance = { id: 'a', url: 'http://localhost:1' }
const other = { id: 'b', url: 'http://localhost:2' }
const list = { active_id: 'a', instances: [instance, other] }

test('the stream follows the current connection and all visible instance cards', () => {
  const changed = { ...list, instances: [instance, { ...other, url: 'http://localhost:3' }] }
  assert.equal(workspaceScope(list, false), workspaceScope(changed, false))
  assert.notEqual(workspaceScope(list, true), workspaceScope(changed, true))
  assert.notEqual(workspaceScope(list, true), workspaceScope({ ...list, active_id: 'b' }, true))
})

test('late activity cannot roll back revisions and progress can change without a new revision', () => {
  const client = new QueryClient()
  const current = { revision: 3, assets_revision: 2, progress: {} }
  applyActivity(client, current)
  applyActivity(client, { ...current, revision: 2 })
  applyActivity(client, { ...current, assets_revision: 1 })
  assert.deepEqual(client.getQueryData(['activity']), current)
  const next = { ...current, progress: { a: { value: 2, max: 3 } } }
  applyActivity(client, next)
  assert.deepEqual(client.getQueryData(['activity']), next)
  client.clear()
})

test('a streamed error beats an older successful read and the next snapshot recovers', async () => {
  const client = new QueryClient()
  const queryKey = engineKey(instance)
  const response = Promise.withResolvers()
  const request = client.fetchQuery({ queryKey, queryFn: () => response.promise })
  const cancelled = assert.rejects(request, /CancelledError/)
  applyStatus(client, list, { statuses: {}, errors: { a: 'Offline' } })
  response.resolve({ instance_id: 'a', status: 'running' })
  await cancelled
  assert.equal(client.getQueryState(queryKey).error.message, 'Offline')
  applyStatus(client, list, { statuses: { a: { instance_id: 'a', status: 'stopped' } }, errors: {} })
  assert.equal(client.getQueryData(queryKey).status, 'stopped')
  assert.equal(client.getQueryState(queryKey).error, null)
  client.clear()
})

test('a heartbeat enables push, timeout resumes polling, hidden and retired streams stop updating', t => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const client = new QueryClient()
  client.setQueryData(registry, list)
  const connections = []
  const states = []
  globalThis.document = new EventTarget()
  globalThis.EventSource = class extends EventTarget {
    constructor(url) { super(); this.url = url; connections.push(this) }
    close() { this.closed = true }
    send(type, data) { this.dispatchEvent(new MessageEvent(type, { data: JSON.stringify(data) })) }
  }
  t.after(() => {
    delete globalThis.EventSource
    delete globalThis.document
    client.clear()
  })
  const stop = observeWorkspace(client, '/api/events?setup=a', live => states.push(live))
  t.mock.timers.tick(0)
  const first = connections[0]
  assert.equal(first.url, '/api/events?setup=a')
  assert.equal(states.length, 0)
  first.send('ping', 1)
  assert.equal(states.at(-1), true)
  first.send('setup', { instance_id: 'a', progress: { state: 'install' } })
  assert.equal(client.getQueryData(setupKey(instance)).state, 'install')
  t.mock.timers.tick(35_000)
  assert.ok(first.closed)
  assert.equal(states.at(-1), false)
  t.mock.timers.tick(3000)
  const second = connections[1]
  second.send('ping', 1)
  assert.equal(states.at(-1), true)
  first.send('setup', { instance_id: 'a', progress: { state: 'failed' } })
  assert.equal(client.getQueryData(setupKey(instance)).state, 'install')
  document.hidden = true
  document.dispatchEvent(new Event('visibilitychange'))
  assert.ok(second.closed)
  t.mock.timers.tick(60_000)
  assert.equal(connections.length, 2)
  document.hidden = false
  document.dispatchEvent(new Event('visibilitychange'))
  t.mock.timers.tick(0)
  assert.equal(connections.length, 3)
  stop()
  assert.ok(connections[2].closed)
  t.mock.timers.tick(60_000)
  assert.equal(connections.length, 3)
})
