import { packResources } from './pack-resources.mjs'
import assert from 'node:assert/strict'
import { spawn, spawnSync } from 'node:child_process'
import { once } from 'node:events'
import { copyFile, mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { join, resolve } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'

const source = resolve(process.argv[2] || 'deploy/release')
const launcher = { darwin: 'start_mac.sh', linux: 'start_linux.sh', win32: 'start_win.bat' }[process.platform]
const arch = { x64: 'amd64', arm64: 'arm64' }[process.arch]
const windows = process.platform === 'win32'
const binary = windows ? 'server_windows_amd64.exe' : `server_${process.platform}_${arch}`
await mkdir('temp/artifacts', { recursive: true })
const temp = await mkdtemp(resolve('temp/artifacts/launch-'))
const cwd = join(temp, 'release with spaces')
try {
  await mkdir(join(cwd, 'bin'), { recursive: true })
  for (const name of [launcher, ...(windows ? [] : ['start.sh']), 'bin/' + binary]) {
    await copyFile(join(source, name), join(cwd, name))
  }
  const server = join(cwd, 'bin', binary)
  const env = { ...process.env }
  for (const key in env) {
    if (/^(STUDIO_|COMFYUI_)/i.test(key)) delete env[key]
  }
  env.STUDIO_API_PORT = '0'
  const missing = spawnSync(server, [], { cwd: temp, env, encoding: 'utf8', timeout: 10000 })
  assert.equal(missing.status, 1, missing.error?.message || missing.stderr)
  assert.match(missing.stderr, /resources\.pak/)

  const pack = join(cwd, 'bin/resources.pak')
  if (process.argv[2]) await copyFile(join(source, 'bin/resources.pak'), pack)
  else await packResources(join(source, 'dist'), pack)
  const example = (await readFile(join(source, '.env.example'), 'utf8'))
    .replace(/^STUDIO_API_PORT=.*$/m, 'STUDIO_API_PORT=0')
    .replace(/^COMFYUI_URL=.*$/m, 'COMFYUI_URL=http://127.0.0.1:1')
  await writeFile(join(cwd, '.env.example'), example)

  async function verify(child, data, name) {
    let output = ''
    child.stdout.on('data', chunk => { output += chunk })
    child.stderr.on('data', chunk => { output += chunk })
    try {
      const deadline = Date.now() + 20000
      let url
      while (!(url = /Workspace running at (http:\/\/127\.0\.0\.1:\d+)/.exec(output)?.[1])) {
        assert.equal(child.exitCode, null, 'Server exited early. ' + output)
        assert(Date.now() < deadline, 'Server startup timed out. ' + output)
        await delay(100)
      }
      const get = async path => {
        const response = await fetch(url + path, { signal: AbortSignal.timeout(5000) })
        assert.equal(response.status, 200, 'GET ' + path)
        return response
      }
      assert.equal((await (await get('/api/health')).json()).status, 'ok')
      const html = await (await get('/')).text()
      const web = await (await get('/version.json')).json()
      if (process.env.RELEASE_TAG) assert.equal('v' + web.version, process.env.RELEASE_TAG)
      for (const path of [web.entry, web.style]) {
        assert(html.includes(path))
        assert((await (await get(path)).arrayBuffer()).byteLength > 0)
      }
      assert((await (await get('/licenses.json')).json()).web.length > 0)
      assert.equal(await (await get('/create/t2i')).text(), html)
      assert.match((await get(web.entry)).headers.get('content-type'), /javascript/)
      assert.match((await get(web.style)).headers.get('content-type'), /css/)
      for (const path of ['/shared/meta.json', '/api/resources/model_inputs.json', '/manifest.json', '/missing.js']) {
        assert.equal((await fetch(url + path)).status, path.startsWith('/api/') ? 401 : 404, path)
      }
      const encoded = await fetch(url + '/', { headers: { 'Accept-Encoding': 'gzip' } })
      assert.equal(encoded.headers.get('content-encoding'), 'gzip')
      assert.equal(await encoded.text(), html)
      const tag = encoded.headers.get('etag')
      assert(tag)
      assert.equal((await fetch(url + '/', { headers: { 'If-None-Match': tag } })).status, 304)
      const head = await fetch(url + web.entry, { method: 'HEAD', headers: { 'Accept-Encoding': 'identity' } })
      assert(Number(head.headers.get('content-length')) > 0)
      assert.equal(await head.text(), '')
      const range = await fetch(url + '/index.html', { headers: { Range: 'bytes=0-9', 'Accept-Encoding': 'gzip' } })
      assert.equal(range.status, 206)
      assert.equal(range.headers.get('content-encoding'), null)
      assert.equal(await range.text(), html.slice(0, 10))
      assert.equal((await fetch(url + '/index.html', { headers: { Range: 'bytes=99999999-' } })).status, 416)
      assert((await readFile(join(cwd, data, 'studio.sqlite3'))).length > 0)
      console.log('Verified ' + binary + ' ' + name)
    } finally {
      if (child.pid && child.exitCode === null) {
        const closed = once(child, 'close')
        if (windows) {
          const stopped = spawnSync('taskkill', ['/pid', String(child.pid), '/t', '/f'], { timeout: 5000 })
          assert.equal(stopped.status, 0, 'Stop the Windows server process tree')
        } else child.kill('SIGTERM')
        const timeout = setTimeout(() => child.kill('SIGKILL'), 5000)
        try { await closed } finally { clearTimeout(timeout) }
      }
    }
  }

  await verify(spawn(server, [], { cwd: temp, env }), 'data', 'without a launcher')
  await rm(join(cwd, 'data'), { recursive: true, maxRetries: 5 })

  const script = join(cwd, launcher)
  const launch = () => windows
    ? spawn(process.env.ComSpec || 'cmd.exe', ['/d', '/c', 'call', script], { cwd: temp, env })
    : spawn('sh', [script], { cwd: temp, env })
  const settings = join(cwd, '.env')
  await verify(launch(), 'data', 'on first launch')
  assert.equal(await readFile(settings, 'utf8'), example)

  const saved = example
    .replace(/^STUDIO_DATA_DIR=.*$/m, 'STUDIO_DATA_DIR=./saved workspace')
    .replace(/\r?\n/g, '\r\n')
  await writeFile(settings, saved)
  await verify(launch(), 'saved workspace', 'with saved settings')
  assert.equal(await readFile(settings, 'utf8'), saved)
} finally {
  // Windows can briefly keep the server executable locked after taskkill returns.
  await rm(temp, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 })
}
