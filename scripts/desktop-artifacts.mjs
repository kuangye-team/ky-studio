import { copyFileSync, mkdirSync, readFileSync, statSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'

const { productName } = JSON.parse(readFileSync(new URL('../src-tauri/tauri.conf.json', import.meta.url)))
const pkg = JSON.parse(readFileSync(new URL('../package.json', import.meta.url)))
export const artifacts = resolve('temp/artifacts/desktop-release')
export const dist = join(artifacts, 'dist')

export function artifactNames(version, target) {
  const base = `${pkg.name}-${version}`
  if (target === 'x86_64-pc-windows-msvc') {
    const installer = `${base}-windows-x64-setup.exe`
    return { source: `nsis/${productName}_${version}_x64-setup.exe`, installer, update: installer, platforms: ['windows-x86_64'] }
  }
  const arch = {
    'universal-apple-darwin': 'universal',
    'aarch64-apple-darwin': 'aarch64',
    'x86_64-apple-darwin': 'x64',
  }[target]
  if (!arch) throw new Error(`Unsupported desktop target: ${target}`)
  const prefix = `${base}-macos-${arch}`
  const platforms = arch === 'universal' ? ['darwin-aarch64', 'darwin-x86_64'] : [`darwin-${target.split('-')[0]}`]
  return { source: `dmg/${productName}_${version}_${arch}.dmg`, installer: `${prefix}.dmg`, update: `${prefix}.app.tar.gz`, platforms }
}

export function writeManifest(directory, version, base, targets) {
  const platforms = {}
  for (const target of targets) {
    const { installer, update, platforms: keys } = artifactNames(version, target)
    for (const name of new Set([installer, update])) {
      if (!statSync(join(directory, name)).size) throw new Error(`Empty release asset: ${name}.`)
    }
    const signature = readFileSync(join(directory, update + '.sig'), 'utf8').trim()
    if (!signature) throw new Error(`Missing signature for ${update}.`)
    for (const key of keys) platforms[key] = { url: `${base}/${update}`, signature }
  }
  const manifest = { version, pub_date: new Date().toISOString(), platforms }
  writeFileSync(join(directory, 'latest.json'), JSON.stringify(manifest, null, 2) + '\n')
}

export function collectInstaller(root, output, target, version, signed) {
  const { source, installer, update } = artifactNames(version, target)
  mkdirSync(output, { recursive: true })
  // Copy the exact product and version. Other builds can share the Tauri cache.
  copyFileSync(join(root, source), join(output, installer))
  if (signed) {
    const payload = update === installer ? source : `macos/${productName}.app.tar.gz`
    if (update !== installer) copyFileSync(join(root, payload), join(output, update))
    copyFileSync(join(root, payload + '.sig'), join(output, update + '.sig'))
  }
  console.log(`Desktop installer: ${join(output, installer)}`)
}
