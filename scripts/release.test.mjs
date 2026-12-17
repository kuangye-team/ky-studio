import assert from 'node:assert/strict'
import { execFileSync, spawnSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { test } from 'node:test'

function workspace(t) {
  mkdirSync('temp/artifacts', { recursive: true })
  const cwd = mkdtempSync(resolve('temp/artifacts/release-test-'))
  t.after(() => rmSync(cwd, { recursive: true, force: true }))
  const write = (file, content = 'fixture') => {
    const path = join(cwd, file)
    mkdirSync(dirname(path), { recursive: true })
    writeFileSync(path, content)
  }
  return { cwd, write }
}

test('server package checks all platforms, excludes local files and pins both images', t => {
  const { cwd, write } = workspace(t)
  const pack = () => execFileSync(process.execPath, [resolve('scripts/package-release.mjs'), 'v1.2.3', 'input', 'out'], {
    cwd, env: { ...process.env, IMAGE_NAME: 'test/studio' }, stdio: 'pipe',
  })
  write('input/dist/version.json', JSON.stringify({ version: '1.2.3', entry: '/app.js', style: '/app.css' }))
  for (const file of ['index.html', 'licenses.json', 'reference.html', 'app.js', 'app.css']) write('input/dist/' + file)
  for (const platform of ['darwin_arm64', 'darwin_amd64', 'linux_arm64', 'linux_amd64']) write('input/bin/server_' + platform)
  assert.throws(pack, /server_windows_amd64/)
  write('input/bin/server_windows_amd64.exe')
  for (const file of ['.env', 'bin/stale', 'dist/.env.local', 'data/studio.sqlite3']) write('input/' + file)
  pack()
  const archive = 'out/ky-studio-1.2.3-bin.tar.gz'
  const list = execFileSync('tar', ['-tzf', archive], { cwd, encoding: 'utf8' })
  assert.doesNotMatch(list, /\.env(?!\.example)|stale|studio\.sqlite3/)
  for (const file of ['release/start_win.bat', 'release/bin/resources.pak']) {
    assert(list.includes(file), file)
  }
  assert.doesNotMatch(list, /release\/(dist|shared|api)\//)
  const packed = execFileSync('tar', ['-xOzf', archive, 'release/bin/resources.pak'], { cwd })
  const contents = execFileSync('tar', ['-tzf', '-'], { input: packed, encoding: 'utf8' })
  for (const name of ['manifest.json', 'dist/index.html', 'shared/meta.json', 'api/resources/model_inputs.json']) {
    assert(contents.includes(name), name)
  }
  assert.doesNotMatch(contents, /\.env|shared\/tests/)
  const compose = execFileSync('tar', ['-xOzf', archive, 'docker/compose.yml'], { cwd, encoding: 'utf8' })
  assert.match(compose, /test\/studio/)
  assert.match(compose, /IMAGE_TAG:-v1\.2\.3\}/)
  assert.match(compose, /IMAGE_TAG:-v1\.2\.3-gpu\}/)
})

test('pre-releases are promoted only after successful upload', { skip: process.platform === 'win32' }, t => {
  const { cwd, write } = workspace(t)
  for (const suffix of ['', '.sha256']) write('temp/artifacts/server-release/ky-studio-1.2.3-bin.tar.gz' + suffix)
  write('temp/artifacts/desktop-release/dist/latest.json')
  const publish = (state, auto = 'true') => {
    const result = spawnSync('bash', ['-c', `
      gh() {
        echo "$*" >> calls
        case "$2" in
          view)
            if [[ "$STATE" == absent ]]; then return 1; fi
            if [[ "$STATE" == stable ]]; then echo false; else echo true; fi ;;
          upload) [[ "$STATE" != failure ]] ;;
        esac
      }
      source "$1"
    `, 'test', resolve('scripts/publish-release.sh')], {
      cwd, encoding: 'utf8',
      env: { ...process.env, RELEASE_TAG: 'v1.2.3', STATE: state, RELEASE_AUTO_LATEST: auto },
    })
    assert.equal(result.status, state === 'failure' ? 1 : 0, result.stderr)
    const calls = readFileSync(join(cwd, 'calls'), 'utf8')
    rmSync(join(cwd, 'calls'))
    return calls
  }
  const pre = publish('prerelease')
  assert.match(pre, /upload v1\.2\.3 .*\.tar\.gz .*\.sha256 .*latest\.json --clobber\nrelease edit .*--prerelease=false --latest/)
  assert.doesNotMatch(pre, /create/)
  assert.match(publish('absent'), /create .*--draft .*\nrelease upload .*\nrelease edit /)
  assert.match(publish('prerelease', 'false'), /--prerelease --latest=false/)
  assert.doesNotMatch(publish('failure'), /edit/)
  assert.doesNotMatch(publish('stable'), /upload|edit/)
})
