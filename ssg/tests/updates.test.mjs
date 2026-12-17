import assert from 'node:assert/strict'
import test from 'node:test'
import { load } from './load.mjs'
import pkg from '../package.json' with { type: 'json' }

const { deploymentChanged, webUpdate } = await load('features/settings/updates')
const scripts = ['/assets/workspace-v1.js']

test('web checks use the workspace API and only reload a deployed build', async t => {
  globalThis.document = { querySelectorAll: () => [] }
  t.after(() => { delete globalThis.document })
  let local = pkg.version
  let upstream = 'v1.10.0'
  const calls = []
  t.mock.method(globalThis, 'fetch', async path => {
    calls.push(path)
    return Response.json({ version: path === '/version.json' ? local : upstream })
  })
  const check = () => webUpdate(new AbortController().signal)
  const update = await check()
  assert.deepEqual(calls, ['/version.json', '/api/latest'])
  assert.equal(update.available_version, '1.10.0')
  assert.equal(update.deploymentId, undefined)
  upstream = '0.0.1'
  assert.equal((await check()).status, 'current')
  upstream = pkg.version
  assert.equal((await check()).status, 'current')
  local = '2.0.0'
  calls.length = 0
  assert.equal((await check()).deploymentId, local)
  assert.deepEqual(calls, ['/version.json'])
})

test('the current workspace and the dev server do not prompt to reload', () => {
  assert.equal(deploymentChanged({ version: pkg.version, entry: scripts[0] }, scripts), false)
  assert.equal(deploymentChanged({ version: pkg.version }, ['/src/main.tsx']), false)
})

test('a new web deployment is detected even when the package version is unchanged', () => {
  assert.equal(deploymentChanged({ version: pkg.version, entry: '/assets/workspace-v2.js' }, scripts), true)
})

test('a stylesheet-only release is detected independently of the shared script', () => {
  const build = { version: pkg.version, entry: scripts[0], style: '/assets/style-v2.css' }
  assert.equal(deploymentChanged(build, [...scripts, build.style]), false)
  assert.equal(deploymentChanged(build, [...scripts, '/assets/style-v1.css']), true)
})
