import assert from 'node:assert/strict'
import test from 'node:test'
import { defaultServiceURL } from '../src/features/instances/config.ts'
import { defaultTarget, environmentName, isLocalService, parseLogin, formatLogin, recommendations, serviceURL } from '../src/features/instances/editor/settings.ts'

test('only one verified running service on a fresh workspace is automatic', () => {
  const service = { url: 'http://127.0.0.1:8180', verified: true, directory: '/ComfyUI' }
  const result = { directories: ['/ComfyUI', '/other'], services: [service] }
  assert.deepEqual(recommendations(result, []), { automatic: true, options: [service, { directory: '/other' }] })
  for (const patch of [
    { services: [] }, { services: [{ ...service, verified: false }] },
    { incomplete: true }, { services: [service, { url: defaultServiceURL, verified: true }] },
  ]) assert.equal(recommendations({ ...result, ...patch }, []).automatic, false)
  assert.equal(recommendations(result, [{ kind: 'remote', url: 'https://example.org' }]).automatic, false)
  assert.deepEqual(recommendations(undefined, []), { options: [], automatic: false })
  assert.deepEqual(recommendations({ services: [], directories: [] }, []), { options: [], automatic: false })
})

test('manual discovery hides saved services and their installations', () => {
  const found = {
    directories: ['/one', '/two', '/three'],
    services: [{ url: 'http://127.0.0.1:8180', directory: '/one' }, { url: defaultServiceURL, directory: '/two' }],
  }
  const saved = [{ kind: 'local', url: 'http://localhost:8180/' }, { kind: 'local', url: 'http://localhost:8189', directory: '/three' }]
  assert.deepEqual(recommendations(found, saved), { options: [found.services[1]], automatic: false })
  assert.equal(environmentName({ directory: '/home/user/ComfyUI-Installs/ComfyUI/ComfyUI' }), 'ComfyUI Desktop')
  assert.equal(environmentName({ directory: 'D:\\ComfyUI_windows_portable\\ComfyUI' }), 'ComfyUI Portable')
})

test('two running services can share an installation and use different ports', () => {
  const first = { url: defaultServiceURL, directory: '/same' }
  const second = { ...first, url: 'http://127.0.0.1:8180' }
  const found = { directories: ['/same'], services: [first, second] }
  assert.deepEqual(recommendations(found, [{ ...first, kind: 'local' }]), { options: [second], automatic: false })
})

test('accepts only a single SSH login with an optional port', () => {
  const target = { host: 'node.example.com', port: 10309, username: 'root' }
  assert.deepEqual(parseLogin('ssh -p 10309 root@node.example.com'), target)
  assert.deepEqual(parseLogin('ssh root@node.example.com -p 10309'), target)
  assert.deepEqual(parseLogin(' ssh -p10309 root@node.example.com '), target)
  assert.equal(parseLogin('ssh alice@server').port, 22)
  for (const s of ['ssh -J host user@server', 'ssh -p 0 user@server', 'ssh user@server; echo test', 'ssh -p 65536 user@server', 'ssh -p22 user@host -p23']) {
    assert.equal(parseLogin(s), null)
  }
})

test('SSH commands reflect edited connection details and never include credentials', () => {
  const ssh = { ...defaultTarget, host: 'node.example.com', password: 'secret', private_key: 'private' }
  assert.equal(formatLogin(ssh), 'ssh -p 22 root@node.example.com')
  assert.equal(formatLogin({ ...ssh, username: 'alice', port: 2222 }), 'ssh -p 2222 alice@node.example.com')
  for (const host of ['server', '127.0.0.1', '2001:db8::1']) {
    const target = { host, port: 12345, username: 'user-1' }
    assert.deepEqual(parseLogin(formatLogin(target)), target)
  }
  for (const patch of [{ port: 0 }, { port: 65536 }, { host: '' }, { host: 'server:22' }, { username: '' }, { username: 'a b' }, { host: 'node -p 22' }]) {
    assert.equal(formatLogin({ ...ssh, ...patch }), '')
  }
})

test('the default service uses the ComfyUI port and accepts custom ports', () => {
  assert.equal(defaultServiceURL, 'http://127.0.0.1:8188')
  assert.equal(serviceURL('127.0.0.1:8180/'), 'http://127.0.0.1:8180')
})

test('service links keep https and subpaths', () => {
  assert.equal(serviceURL(' https://studio.example.com/service/ '), 'https://studio.example.com/service')
})

test('only loopback service hosts are local', () => {
  for (const url of ['localhost:8180', 'http://127.0.0.1:8188/', 'https://[::1]/comfy', 'LOCALHOST']) {
    assert.equal(isLocalService(url), true)
  }
  for (const url of ['localhost.example.com', 'https://example.com/localhost', '192.168.1.5:8180', 'http://']) {
    assert.equal(isLocalService(url), false)
  }
})
