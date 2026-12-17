import { spawnSync } from 'node:child_process'
import { join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { parseArgs } from 'node:util'
import { desktopConfig } from './desktop-config.mjs'
import { artifacts, collectInstaller, dist, writeManifest } from './desktop-artifacts.mjs'

const [command, ...args] = process.argv.slice(2)
const { values: options } = parseArgs({
  args, strict: false,
  options: {
    target: { type: 'string', short: 't' },
    bundles: { type: 'string', short: 'b', multiple: true },
    debug: { type: 'boolean', short: 'd' },
  },
})

try {
  const bundle = command === 'build' && !options['no-bundle'] && !options.help && !options.h && !options.version && !options.V
  const { env, config, base } = desktopConfig({ release: bundle && !options.debug })
  if (!config.plugins.updater.pubkey && (command === 'dev' || bundle)) {
    console.warn('Set desktop.app.TAURI_UPDATER_PUBLIC_KEY in .env.json to enable update checks.')
  }
  const cli = fileURLToPath(import.meta.resolve('@tauri-apps/cli/tauri.js'))
  const result = spawnSync(process.execPath, [cli, command, '--config', JSON.stringify(config), ...args], {
    env, stdio: 'inherit',
  })
  if (result.error) throw result.error
  if (result.status !== 0) process.exit(result.status ?? 1)
  if (bundle) {
    const bundles = options.bundles?.flatMap(value => value.split(','))
    if (!bundles || bundles.includes('dmg') || bundles.includes('nsis')) {
      const native = process.platform === 'darwin'
        ? (process.arch === 'arm64' ? 'aarch64-apple-darwin' : 'x86_64-apple-darwin')
        : 'x86_64-pc-windows-msvc'
      const target = options.target || native
      const profile = options.debug ? 'debug' : 'release'
      const root = resolve(env.CARGO_TARGET_DIR || 'temp/cache/cargo-target', options.target || '', profile, 'bundle')
      // Keep a verification-only rebuild from replacing a signed installer beside its signature.
      const signed = config.bundle.createUpdaterArtifacts
      const output = signed ? dist : join(artifacts, profile)
      collectInstaller(root, output, target, config.version, signed)
      // CI combines both platforms after verifying the signatures.
      if (base && !env.RELEASE_TAG) writeManifest(output, config.version, base, [target])
    }
  }
} catch (error) {
  console.error(error.message)
  process.exitCode = 1
}
