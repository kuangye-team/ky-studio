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
  const pack = join(cwd, 'bin/resources.pak')
  if (process.argv[2]) await copyFile(join(source, 'bin/resources.pak'), pack)
  else await packResources(join(source, 'dist'), pack)
  const example = (await readFile(join(source, '.env.example'), 'utf8'))
    .replace(/^STUDIO_API_PORT=.*$/m, 'STUDIO_API_PORT=0')
    .replace(/^COMFYUI_URL=.*$/m, 'COMFYUI_URL=http://127.0.0.1:1')
  await writeFile(join(cwd, '.env.example'), example)

  for (const firstRun of [true, false]) {
    const expected = firstRun ? example : example
      .replace(/^STUDIO_DATA_DIR=.*$/m, 'STUDIO_DATA_DIR=./saved workspace')
      .replace(/\r?\n/g, '\r\n')
    if (!firstRun) await writeFile(join(cwd, '.env'), expected)
    const script = join(cwd, launcher)
    const child = windows
      ? spawn(process.env.ComSpec || 'cmd.exe', ['/d', '/c', 'call', script], { cwd: temp })
      : spawn('sh', [script], { cwd: temp })
    let output = ''
    child.stdout.on('data', chunk => { output += chunk })
    child.stderr.on('data', chunk => { output += chunk })
    try {
      const deadline = Date.now() + 20000
      let url
      while (!(url = /Workspace running at (http:\/\/127\.0\.0\.1:\d+)/.exec(output)?.[1])) {
        assert.equal(child.exitCode, null, 'Launcher exited early. ' + output)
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
      assert.equal(await readFile(join(cwd, '.env'), 'utf8'), expected)
      assert((await readFile(join(cwd, firstRun ? 'data' : 'saved workspace', 'studio.sqlite3'))).length > 0)
      console.log('Verified ' + binary + (firstRun ? ' on first launch' : ' with saved settings'))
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
} finally {
  // Windows can briefly keep the server executable locked after taskkill returns.
  await rm(temp, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 })
}
