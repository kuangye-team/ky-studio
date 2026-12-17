import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { createHash, createPublicKey, verify } from 'node:crypto'
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { test } from 'node:test'
import { parseEnv } from 'node:util'
import { artifactNames, collectInstaller, writeManifest } from './desktop-artifacts.mjs'
import { desktopConfig, signPathEnabled } from './desktop-config.mjs'
import { initEnv } from './init-env.mjs'

function workspace(t, app, shared) {
  mkdirSync('temp/artifacts', { recursive: true })
  const cwd = mkdtempSync(resolve('temp/artifacts/desktop-test-'))
  t.after(() => rmSync(cwd, { recursive: true, force: true }))
  writeFileSync(join(cwd, '.env.json.example'), readFileSync('.env.json.example'))
  if (app) writeFileSync(join(cwd, '.env.json'), JSON.stringify({ desktop: { app }, shared }))
  return cwd
}

const pubkey = Buffer.from(`untrusted comment: test public key\nRW${'A'.repeat(54)}\n`).toString('base64')
const mirror = 'https://mirror.kuangye.team/github/kuangye-team/ky-studio/releases/latest/download/latest.json'
const defaults = 'https://studio.kuangye.team/api/latest,' + mirror

test('the web logo matches the desktop icon at the same resolution', () => {
  const logo = readFileSync('ssg/public/logo.png')
  assert.ok(logo.equals(readFileSync('src-tauri/icons/128x128.png')))
})

test('desktop settings stay out of web, API and Docker files and the development app needs only a public key', t => {
  const app = {
    RELEASE_VERSION: 'v1.2.3', TAURI_UPDATER_PUBLIC_KEY: pubkey, TAURI_SIGNING_PRIVATE_KEY: '/secure path/example.key',
    TAURI_SIGNING_PRIVATE_KEY_PASSWORD: 'secret #$"', APPLE_PASSWORD: 'secret',
  }
  const directory = workspace(t, app)
  for (const folder of ['api', 'ssg']) mkdirSync(join(directory, folder))
  const files = initEnv(directory, {})
  assert.deepEqual(files, ['api/.env.local', 'ssg/.env.local', '.env'])
  for (const file of files) assert.doesNotMatch(readFileSync(join(directory, file), 'utf8'), /TAURI_|APPLE_|secret|example\.key/)
  assert.deepEqual(initEnv(directory, {}), [])

  const { env, config } = desktopConfig({ directory, release: false, inherited: {} })
  assert.equal(env.RELEASE_VERSION, '1.2.3')
  assert.equal(config.version, env.RELEASE_VERSION)
  assert.deepEqual(config.plugins.updater, { pubkey })
  assert.equal(env.LATEST_JSON_URLS, defaults)
  for (const file of files) {
    const values = parseEnv(readFileSync(join(directory, file), 'utf8'))
    assert.equal(values.LATEST_JSON_URLS, file.startsWith('ssg/') ? undefined : defaults)
  }
  assert.equal(config.bundle.createUpdaterArtifacts, false)
  assert.equal(env.TAURI_SIGNING_PRIVATE_KEY, undefined)
  assert.equal(env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD, undefined)
  assert.equal(env.APPLE_PASSWORD, undefined)

  const signed = desktopConfig({ directory, release: true, inherited: {} })
  assert.equal(signed.config.bundle.createUpdaterArtifacts, true)
  assert.equal(signed.base, 'https://github.com/kuangye-team/ky-studio/releases/download/v1.2.3')
  assert.equal(signed.env.TAURI_SIGNING_PRIVATE_KEY, app.TAURI_SIGNING_PRIVATE_KEY)
  assert.equal(signed.env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD, app.TAURI_SIGNING_PRIVATE_KEY_PASSWORD)
  assert.doesNotMatch(JSON.stringify(signed.config), /secret|example\.key/)
})

test('local installers share the ordered API sources and can receive updates without the signing key', t => {
  const url = 'https://example.org/local'
  const directory = workspace(t, { TAURI_UPDATER_PUBLIC_KEY: pubkey }, {
    LATEST_JSON_URLS: [` ${url} `, mirror, url],
  })
  for (const folder of ['api', 'ssg']) mkdirSync(join(directory, folder))
  initEnv(directory, {})
  const build = inherited => desktopConfig({ directory, inherited, release: true })
  const local = build({ LATEST_JSON_URLS: '' })
  assert.deepEqual(local.config.plugins.updater, { pubkey })
  assert.equal(local.env.LATEST_JSON_URLS, [url, mirror].join(','))
  for (const file of ['api/.env.local', '.env']) {
    assert.equal(parseEnv(readFileSync(join(directory, file), 'utf8')).LATEST_JSON_URLS, local.env.LATEST_JSON_URLS)
  }
  assert.equal(local.config.bundle.createUpdaterArtifacts, false)
  assert.equal(build({ LATEST_JSON_URLS: url }).env.LATEST_JSON_URLS, url)
  assert.equal(build({ LATEST_JSON_URLS: `${mirror}, ${url}` }).env.LATEST_JSON_URLS, `${mirror},${url}`)
  for (const value of ['http://example.org', 'invalid', 'https://user:pass@example.org', 'https://example.org/#latest', '']) {
    assert.throws(() => build({ LATEST_JSON_URLS: `${url},${value}` }), /HTTPS/)
  }
  assert.throws(() => build({ TAURI_UPDATER_PUBLIC_KEY: '/path/to/key' }), /\.pub file/)
  assert.throws(() => build({ RELEASE_VERSION: 'bad' }), /RELEASE_VERSION/)
  assert.throws(() => build({ RELEASE_TAG: 'v1.2.3' }), /TAURI_SIGNING_PRIVATE_KEY/)
})

test('server-only HTTP sources work and invalid lists fail before writing files', t => {
  const directory = workspace(t, {}, { LATEST_JSON_URLS: ['http://localhost:8081/feed'] })
  for (const folder of ['api', 'ssg']) mkdirSync(join(directory, folder))
  assert.throws(() => initEnv(directory, { LATEST_JSON_URLS: 'https://example.org,invalid' }), /LATEST_JSON_URLS/)
  assert.deepEqual(readdirSync(join(directory, 'api')), [])
  initEnv(directory, {})
  assert.equal(parseEnv(readFileSync(join(directory, 'api/.env.local'), 'utf8')).LATEST_JSON_URLS, 'http://localhost:8081/feed')
  assert.throws(() => desktopConfig({ directory, release: false, inherited: {} }), /HTTPS/)
  for (const value of [[], [null], 'ftp://example.org', ['https://example.org,invalid']]) {
    writeFileSync(join(directory, '.env.json'), JSON.stringify({ shared: { LATEST_JSON_URLS: value } }))
    assert.throws(() => initEnv(directory, {}), /LATEST_JSON_URLS/)
  }
})

test('tag builds use process credentials without a local config and require both keys', t => {
  const directory = workspace(t)
  const dev = desktopConfig({ directory, release: false, inherited: {} })
  assert.deepEqual(dev.config.plugins.updater, { pubkey: '' })
  const build = inherited => desktopConfig({ directory, inherited, release: true })
  assert.throws(() => build({}), /TAURI_UPDATER_PUBLIC_KEY/)
  const signed = build({
    RELEASE_TAG: 'v1.2.3', RELEASE_VERSION: '0.0.1', GITHUB_REPOSITORY: 'example/studio',
    TAURI_UPDATER_PUBLIC_KEY: pubkey, TAURI_SIGNING_PRIVATE_KEY: 'private', LATEST_JSON_URLS: '',
  })
  assert.equal(signed.config.version, '1.2.3')
  assert.equal(signed.config.bundle.createUpdaterArtifacts, true)
  assert.equal(signed.env.LATEST_JSON_URLS, defaults)
  assert.equal(signed.base, 'https://github.com/example/studio/releases/download/v1.2.3')
  assert.deepEqual(readdirSync(directory), ['.env.json.example'])
})

test('local Mac manifests only advertise the architecture in the installer', t => {
  const cwd = workspace(t)
  for (const [cpu, arch] of [['aarch64', 'aarch64'], ['x86_64', 'x64']]) {
    const target = cpu + '-apple-darwin'
    const names = artifactNames('1.2.3', target)
    assert.equal(names.source, `dmg/Ky Studio_1.2.3_${arch}.dmg`)
    assert.equal(names.installer, `ky-studio-1.2.3-macos-${arch}.dmg`)
    for (const file of [names.installer, names.update, names.update + '.sig']) writeFileSync(join(cwd, file), 'fixture')
    writeManifest(cwd, '1.2.3', 'https://example.org/files', [target])
    const { platforms } = JSON.parse(readFileSync(join(cwd, 'latest.json')))
    assert.deepEqual(platforms, { ['darwin-' + cpu]: { url: 'https://example.org/files/' + names.update, signature: 'fixture' } })
  }
})

test('release files and update URLs use the tagged Ky Studio bundles', t => {
  const cwd = workspace(t)
  const env = { ...process.env, RELEASE_TAG: 'v1.2.3', GITHUB_REPOSITORY: 'example/studio' }
  const folder = join(cwd, 'temp/artifacts/desktop-release/dist')
  const collect = target => collectInstaller(join(cwd, target), folder, target, '1.2.3', true)
  const bundle = (target, name, content) => {
    const file = join(cwd, target, name)
    mkdirSync(dirname(file), { recursive: true })
    writeFileSync(file, content)
  }
  const mac = 'universal-apple-darwin'
  const win = 'x86_64-pc-windows-msvc'
  bundle(mac, 'dmg/Ky Studio_1.2.3_universal.dmg', 'installer')
  bundle(mac, 'macos/Ky Studio.app.tar.gz', 'mac update')
  bundle(mac, 'macos/Ky Studio.app.tar.gz.sig', 'mac signature')
  bundle(win, 'nsis/Ky Studio_1.2.2_x64-setup.exe', 'old installer')
  bundle(win, 'nsis/Other_1.2.3_x64-setup.exe', 'other installer')
  assert.throws(() => collect(win), /Ky Studio_1\.2\.3_x64-setup\.exe/)
  bundle(win, 'nsis/Ky Studio_1.2.3_x64-setup.exe', 'windows update')
  bundle(win, 'nsis/Ky Studio_1.2.3_x64-setup.exe.sig', 'windows signature')
  collect(mac)
  collect(win)
  execFileSync(process.execPath, [resolve('scripts/desktop-release.mjs')], { cwd, env, stdio: 'pipe' })

  const read = name => readFileSync(join(folder, name), 'utf8')
  const archive = 'ky-studio-1.2.3-macos-universal.app.tar.gz'
  const exe = 'ky-studio-1.2.3-windows-x64-setup.exe'
  const dmg = 'ky-studio-1.2.3-macos-universal.dmg'
  assert.deepEqual(readdirSync(folder).sort(), [archive, archive + '.sig', dmg, exe, exe + '.sig', 'latest.json'].sort())
  assert.equal(read(dmg), 'installer')
  assert.equal(read(archive), 'mac update')
  assert.equal(read(exe), 'windows update')
  const { platforms } = JSON.parse(read('latest.json'))
  const base = 'https://github.com/example/studio/releases/download/v1.2.3/'
  assert.deepEqual(platforms['darwin-aarch64'], { url: base + archive, signature: 'mac signature' })
  assert.deepEqual(platforms['darwin-x86_64'], platforms['darwin-aarch64'])
  assert.deepEqual(platforms['windows-x86_64'], { url: base + exe, signature: 'windows signature' })
})

test('SignPath is optional and checks required settings before the build', () => {
  assert.equal(signPathEnabled({}), false)
  assert.equal(signPathEnabled({ SIGNPATH_ENABLED: 'false' }), false)
  assert.throws(() => signPathEnabled({ SIGNPATH_ENABLED: 'yes' }), /true or false/)
  const settings = {
    SIGNPATH_API_TOKEN: 'token', SIGNPATH_ORGANIZATION_ID: 'organization',
    SIGNPATH_PROJECT_SLUG: 'project', SIGNPATH_SIGNING_POLICY_SLUG: 'policy',
  }
  const env = { ...settings, SIGNPATH_ENABLED: 'true' }
  assert.equal(signPathEnabled(env), true)
  for (const key of Object.keys(settings)) {
    assert.throws(() => signPathEnabled({ ...env, [key]: ' ' }), new RegExp(key))
  }
})

test('the updater signature and checksums cover the installer returned by SignPath', t => {
  const cwd = workspace(t)
  const folder = join(cwd, 'temp/artifacts/desktop-release/dist')
  const signed = join(cwd, 'signed')
  mkdirSync(folder, { recursive: true })
  mkdirSync(signed)
  const target = 'x86_64-pc-windows-msvc'
  const { installer } = artifactNames('1.2.3', target)
  const key = join(cwd, 'test.key')
  const env = { ...process.env, RELEASE_TAG: 'v1.2.3', TAURI_SIGNING_PRIVATE_KEY_PASSWORD: '' }
  const finalize = privateKey => execFileSync(process.execPath, [resolve('scripts/finalize-windows-signing.mjs'), signed], {
    cwd, stdio: 'pipe', env: { ...env, TAURI_SIGNING_PRIVATE_KEY: privateKey },
  })
  writeFileSync(join(folder, installer), 'unsigned')
  assert.throws(() => finalize(''), /Missing or empty SignPath installer/)
  writeFileSync(join(signed, installer), 'returned installer')
  writeFileSync(join(signed, installer + '.sig'), 'stale')
  assert.throws(() => finalize(''), /TAURI_SIGNING_PRIVATE_KEY is required/)
  assert.equal(readFileSync(join(folder, installer), 'utf8'), 'unsigned')

  execFileSync(process.execPath, [resolve('node_modules/@tauri-apps/cli/tauri.js'),
    'signer', 'generate', '--ci', '--password', '', '--write-keys', key], { cwd, env, stdio: 'pipe' })
  // Minisign packets start with the algorithm and eight-byte key ID.
  const packet = data => Buffer.from(Buffer.from(data, 'base64').toString().split('\n')[1], 'base64').subarray(10)
  const publicKey = createPublicKey({
    key: Buffer.concat([Buffer.from('302a300506032b6570032100', 'hex'), packet(readFileSync(key + '.pub', 'utf8'))]),
    format: 'der', type: 'spki',
  })
  for (const privateKey of [key, readFileSync(key, 'utf8')]) {
    finalize(privateKey)
    const read = name => readFileSync(join(folder, name), 'utf8')
    assert.equal(read(installer), 'returned installer')
    for (const name of [installer, installer + '.sig']) {
      assert.equal(read(name + '.sha256'), createHash('sha256').update(read(name)).digest('hex') + '  ' + name + '\n')
    }
    writeManifest(folder, '1.2.3', 'https://example.org/files', [target])
    const { signature } = JSON.parse(read('latest.json')).platforms['windows-x86_64']
    const valid = bytes => verify(null, createHash('blake2b512').update(bytes).digest(), publicKey, packet(signature))
    assert.equal(valid(read(installer)), true)
    assert.equal(valid('unsigned'), false)
  }
})
