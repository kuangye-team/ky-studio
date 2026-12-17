import { createArchive, packResources } from './pack-resources.mjs'
import { createHash } from 'node:crypto'
import { createReadStream } from 'node:fs'
import { chmod, copyFile, mkdir, mkdtemp, readFile, rm, stat, writeFile } from 'node:fs/promises'
import { basename, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = fileURLToPath(new URL('../', import.meta.url))
const deploy = join(root, 'deploy')
const version = /^v?(\d+\.\d+\.\d+)$/.exec(process.argv[2] || '')?.[1]
if (!version) throw new Error('Usage: node scripts/package-release.mjs vMAJOR.MINOR.PATCH [source] [output]')
const source = resolve(process.argv[3] || join(deploy, 'release'))
const output = resolve(process.argv[4] || join(root, 'temp/artifacts/server-release'))
const image = process.env.IMAGE_NAME || 'kyteam/ky-studio'
if (!/^[a-z0-9][a-z0-9._/-]*$/.test(image)) throw new Error('Expected a Docker Hub repository without a tag.')

const binaries = [
  'server_darwin_amd64', 'server_darwin_arm64',
  'server_linux_amd64', 'server_linux_arm64', 'server_windows_amd64.exe',
]
const web = JSON.parse(await readFile(join(source, 'dist/version.json'), 'utf8'))
if (web.version !== version) throw new Error('The web build must match the release tag.')
for (const file of [
  ...binaries.map(name => 'bin/' + name),
  'dist/index.html', 'dist/licenses.json', 'dist/reference.html', 'dist' + web.entry, 'dist' + web.style,
]) {
  const info = await stat(join(source, file))
  if (!info.isFile() || !info.size) throw new Error('Missing or empty release input: ' + file)
}

await mkdir(output, { recursive: true })
const stage = await mkdtemp(join(output, 'stage-'))
try {
  const server = join(stage, 'release')
  await mkdir(join(server, 'bin'), { recursive: true })
  await mkdir(join(stage, 'docker'))
  await copyFile(join(root, 'LICENSE'), join(stage, 'LICENSE'))
  // Only ship the selected binaries, public resources and configuration templates.
  for (const name of binaries) {
    const path = join(server, 'bin', name)
    await copyFile(join(source, 'bin', name), path)
    await chmod(path, 0o755)
  }
  for (const name of ['.env.example', 'start.sh', 'start_linux.sh', 'start_mac.sh', 'start_win.bat']) {
    const path = join(server, name)
    const text = await readFile(join(deploy, 'release', name), 'utf8')
    await writeFile(path, text.replace(/\r?\n/g, name.endsWith('.bat') ? '\r\n' : '\n'))
    if (name.endsWith('.sh')) await chmod(path, 0o755)
  }
  await packResources(join(source, 'dist'), join(server, 'bin/resources.pak'))
  // Keep profile-specific defaults so switching to gpu also selects the matching image.
  for (const file of ['docker/compose.yml', 'docker/.env.example']) {
    const template = await readFile(join(deploy, file), 'utf8')
    await writeFile(join(stage, file), template.replace(/\blatest\b/g, 'v' + version)
      .replaceAll('kyteam/ky-studio', image))
  }
  const filename = `ky-studio-${version}-bin.tar.gz`
  const archive = join(output, filename)
  createArchive(archive, stage, ['docker', 'release', 'LICENSE'])
  const hash = createHash('sha256')
  for await (const chunk of createReadStream(archive)) hash.update(chunk)
  await writeFile(archive + '.sha256', `${hash.digest('hex')}  ${filename}\n`)
  console.log('Packaged ' + filename)
} finally {
  await rm(stage, { recursive: true, force: true })
}
