import assert from 'node:assert/strict'
import test from 'node:test'
import { load } from './load.mjs'
import { QueryObserver } from '@tanstack/react-query'

const { createClient } = await load('shared/api/query')
const { assetPage, addAsset, removeAsset, refreshAssets } = await load('features/assets/queries')
const { storeJob, removeJob, jobListPath, refreshActivity } = await load('features/jobs/queries')
const { instanceKey } = await load('features/instances/keys')
const { transferPollInterval } = await load('features/models/tasks')
const { ffmpegQuery, ffmpegSetup } = await load('features/settings/ffmpeg')
const { ApiError } = await load('shared/api/client')

test('FFmpeg checks use the selected copy and refresh both tools before generation', async t => {
  const client = createClient()
  t.after(() => client.clear())
  const installed = { ffmpeg: { version: '9' }, ffprobe: { version: '9' } }
  const partial = { ...installed, ffprobe: { version: null, path: '/bin/ffprobe' } }
  const status = { mode: 'system', system: installed, downloaded: installed, download: { status: 'idle' } }
  t.mock.method(globalThis, 'fetch', async path => {
    assert.equal(path, '/api/components/ffmpeg')
    return Response.json(status)
  })
  const check = async () => ffmpegSetup(await client.fetchQuery(ffmpegQuery))
  assert.equal(await check(), undefined)
  status.system = partial
  assert.equal(await check(), 'setup')
  status.mode = 'downloaded'
  assert.equal(await check(), undefined)
  status.downloaded = partial
  for (const stage of ['testing', 'downloading', 'installing']) {
    status.download.status = stage
    assert.equal(await check(), 'installing')
  }
  status.download.status = 'error'
  assert.equal(await check(), 'setup')
})

test('media pages retain literal search terms, categories and reference exclusions', () => {
  const { queryKey } = assetPage({
    kind: 'image', origin: 'generated', q: ' % + _ ', offset: 24, limit: 12, excludeIds: ['b', 'a', 'b'],
  })
  assert.deepEqual(queryKey, ['assets', 'pages', 'limit=12&offset=24&kind=image&origin=generated&q=%25+%2B+_&exclude=a%2Cb'])
  assert.deepEqual(assetPage({ kind: 'all', origin: 'all', q: ' ' }).queryKey, ['assets', 'pages', 'limit=30&offset=0'])
})

test('media changes cancel superseded reads and refresh only the visible page', async () => {
  const client = createClient()
  const { queryKey } = assetPage({ kind: 'image' })
  const hidden = assetPage({ kind: 'image', offset: 30 }).queryKey
  client.setQueryData(hidden, { items: [], total: 30 })
  const request = Promise.withResolvers()
  let signal
  let reads = 0
  const asset = { id: 'a', kind: 'image' }
  const observer = new QueryObserver(client, {
    queryKey,
    queryFn: async context => {
      reads++
      if (reads > 1) return { items: reads === 2 ? [asset] : [] }
      signal = context.signal
      return request.promise
    },
  })
  const unsubscribe = observer.subscribe(() => {})
  addAsset(client, asset)
  request.resolve({ items: [] })
  await client.getQueryCache().find({ queryKey }).promise
  assert.ok(signal.aborted)
  assert.deepEqual(client.getQueryData(queryKey).items, [asset])
  assert.deepEqual(client.getQueryData(['assets', 'item', 'a']), asset)
  assert.ok(client.getQueryState(hidden).isInvalidated)
  removeAsset(client, 'a')
  await client.getQueryCache().find({ queryKey }).promise
  assert.deepEqual(client.getQueryData(queryKey).items, [])
  assert.equal(client.getQueryData(['assets', 'item', 'a']), null)
  unsubscribe()
  refreshAssets(client)
  assert.equal(reads, 3)
  client.clear()
})

test('history requests keep filters and literal search terms on every page', () => {
  const all = jobListPath({ offset: 0, limit: 30, category: 'all', status: 'all', q: 'all' })
  assert.equal(all, '/jobs?offset=0&limit=30&q=all')
  const filtered = jobListPath({ offset: 12, limit: 12, mode: 'r2v', status: 'completed', with_outputs: true, q: '% + _' })
  assert.equal(filtered, '/jobs?offset=12&limit=12&mode=r2v&status=completed&with_outputs=true&q=%25+%2B+_')
})

test('progress and idle checks leave history and media pages cached until their revisions change', () => {
  const client = createClient()
  const history = ['jobs', 'page', '/jobs?offset=0&limit=30']
  const library = assetPage({}).queryKey
  const initial = { revision: 1, assets_revision: 1, progress: {} }
  client.setQueryData(history, { items: [] })
  client.setQueryData(library, { items: [] })
  refreshActivity(client, initial, { ...initial, progress: { a: { value: 2, max: 3 } } })
  assert.ok(!client.getQueryState(history).isInvalidated)
  assert.ok(!client.getQueryState(library).isInvalidated)
  refreshActivity(client, initial, { ...initial, revision: 2 })
  assert.ok(client.getQueryState(history).isInvalidated)
  assert.ok(!client.getQueryState(library).isInvalidated)
  client.setQueryData(history, { items: [] })
  refreshActivity(client, initial, { ...initial, assets_revision: 2 })
  assert.ok(!client.getQueryState(history).isInvalidated)
  assert.ok(client.getQueryState(library).isInvalidated)
  client.clear()
})

test('job detail writes supersede pending reads and keep terminal states', async () => {
  const running = { id: 'a', status: 'running', updated_at: '2' }
  const done = { ...running, status: 'completed', updated_at: '3' }
  const client = createClient()
  const key = ['jobs', 'detail', 'a']
  storeJob(client, running)
  storeJob(client, { ...running, status: 'queued', updated_at: '1' })
  assert.deepEqual(client.getQueryData(key), running)
  let signal
  const request = Promise.withResolvers()
  const pending = client.fetchQuery({
    queryKey: key,
    queryFn: context => {
      signal = context.signal
      return request.promise
    },
  })
  storeJob(client, done)
  request.resolve(running)
  await pending
  assert.ok(signal.aborted)
  storeJob(client, running)
  assert.deepEqual(client.getQueryData(key), done)
  removeJob(client, 'a')
  assert.equal(client.getQueryData(key), undefined)
  client.clear()
})

test('engine cache is scoped to an instance and its connection settings', () => {
  const a = { id: 'a', url: 'http://localhost', directory: '/app' }
  const key = instanceKey(a)
  for (const changed of [{ id: 'b' }, { directory: '/other' }, { url: 'http://remote' }]) {
    assert.notDeepEqual(instanceKey({ ...a, ...changed }), key)
  }
  assert.deepEqual(instanceKey({ ...a, name: 'New label' }), key)
})

test('only active transfers keep polling', () => {
  for (const status of ['queued', 'running', 'stopping']) {
    assert.ok(transferPollInterval({ status }) > 0)
  }
  for (const status of ['stopped', 'failed', 'completed']) {
    assert.equal(transferPollInterval({ status }), false)
  }
})

test('a removed transfer stops polling while a connection error is retried', () => {
  const task = { kind: 'install', status: 'running' }
  const removed = new ApiError('Removed', 404)
  const offline = new ApiError('Offline', 503)
  assert.equal(transferPollInterval(task, removed), false)
  assert.ok(transferPollInterval(task, offline) > 0)
})
