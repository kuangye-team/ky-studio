import assert from 'node:assert/strict'
import test from 'node:test'
import { load } from './load.mjs'
import { QueryClient } from '@tanstack/react-query'

const { engineKey } = await load('features/instances/keys')
const { sceneLabel, hasPublicLibrary } = await load('features/instances/scenes')
const { readStatus, statusInterval } = await load('features/instances/status')
const running = { instance_id: 'a', status: 'running' }
const stopped = { instance_id: 'b', status: 'stopped' }

test('the reported scene determines the label and public model availability', () => {
  for (const [scene, label, available] of [
    ['standard', 'Standard instance', false],
    ['autodl-container', 'AutoDL container', true],
    ['autodl-app', 'AutoDL app', true],
  ]) {
    assert.equal(sceneLabel(scene), label)
    assert.equal(hasPublicLibrary(scene), available)
  }
})

function read(client, id, refresh = false) {
  const instance = { id }
  return client.fetchQuery({
    queryKey: engineKey(instance),
    queryFn: ({ signal }) => readStatus(client, instance, signal, refresh),
  })
}

test('cards share one request and slow or failed instances do not block the others', async t => {
  const client = new QueryClient()
  const slow = Promise.withResolvers()
  const fetch = t.mock.method(globalThis, 'fetch', async path => {
    if (path === '/api/instances/b/status?refresh=false') return slow.promise
    assert.equal(path, '/api/instances/statuses?ids=a,b,c')
    return Response.json({ statuses: { a: running }, errors: { c: 'Not reachable' }, pending: ['b'] })
  })
  const first = read(client, 'a')
  const second = read(client, 'b')
  const failed = assert.rejects(read(client, 'c'), /Not reachable/)
  assert.deepEqual(await first, running)
  await failed
  assert.equal(client.getQueryState(engineKey({ id: 'b' })).fetchStatus, 'fetching')
  slow.resolve(Response.json(stopped))
  assert.deepEqual(await second, stopped)
  assert.equal(fetch.mock.callCount(), 2)
  client.clear()
})

test('leaving one card keeps the shared fetch alive for other observers', async t => {
  const client = new QueryClient()
  const started = Promise.withResolvers()
  const response = Promise.withResolvers()
  t.mock.method(globalThis, 'fetch', async (_path, { signal }) => {
    started.resolve(signal)
    return response.promise
  })
  const first = read(client, 'a')
  const cancelled = assert.rejects(read(client, 'b'), /CancelledError/)
  const signal = await started.promise
  await client.cancelQueries({ queryKey: engineKey({ id: 'b' }) })
  assert.equal(signal.aborted, false)
  response.resolve(Response.json({ statuses: { a: running }, errors: {}, pending: ['b'] }))
  assert.deepEqual(await first, running)
  await cancelled
  assert.equal(client.getQueryData(engineKey({ id: 'b' })), undefined)
  client.clear()
})

test('a newer streamed status survives an older HTTP snapshot', async t => {
  const client = new QueryClient()
  const response = Promise.withResolvers()
  t.mock.method(globalThis, 'fetch', () => response.promise)
  const initial = read(client, 'a')
  client.setQueryData(engineKey({ id: 'a' }), running)
  response.resolve(Response.json({ instance_id: 'a', status: 'starting' }))
  assert.deepEqual(await initial, running)
  assert.deepEqual(client.getQueryData(engineKey({ id: 'a' })), running)
  client.clear()
})

test('a streamed result avoids following up an already completed slow probe', async t => {
  const client = new QueryClient()
  const fetch = t.mock.method(globalThis, 'fetch', async () =>
    Response.json({ statuses: { a: running }, errors: {}, pending: ['b'] }))
  const batch = Promise.all([read(client, 'a'), read(client, 'b')])
  client.setQueryData(engineKey({ id: 'b' }), stopped)
  assert.deepEqual(await batch, [running, stopped])
  assert.equal(fetch.mock.callCount(), 1)
  client.clear()
})

test('single reads reuse probes and manual refresh bypasses the cache', async t => {
  const client = new QueryClient()
  const fetch = t.mock.method(globalThis, 'fetch', async () => Response.json(running))
  await read(client, 'a')
  await read(client, 'a', true)
  assert.deepEqual(fetch.mock.calls.map(call => call.arguments[0]), [
    '/api/instances/a/status?refresh=false',
    '/api/instances/a/status?refresh=true',
  ])
  client.clear()
})

test('a stream that connected during a slow batch supplies pending cards without more HTTP', async t => {
  const client = new QueryClient()
  let live = false
  const fetch = t.mock.method(globalThis, 'fetch', async () => {
    live = true
    return Response.json({ statuses: { a: running }, errors: {}, pending: ['b'] })
  })
  const slow = readStatus(client, { id: 'b' }, new AbortController().signal, false, () => live)
  assert.deepEqual(await Promise.all([read(client, 'a'), slow]), [running, null])
  assert.equal(fetch.mock.callCount(), 1)
  assert.equal(statusInterval('other', null), 2500)
  client.clear()
})

test('fallback polling distinguishes current, other, starting and read-only observers', () => {
  assert.equal(statusInterval('active', running), 6000)
  assert.equal(statusInterval('other', stopped), 60_000)
  assert.equal(statusInterval('other', { status: 'starting' }), 2500)
  assert.equal(statusInterval(false, { status: 'starting' }), false)
})
