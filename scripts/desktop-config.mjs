import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { latestUrls, readConfig } from './init-env.mjs'

const pkg = JSON.parse(readFileSync(new URL('../package.json', import.meta.url)))

export function releaseVersion(value) {
  const version = /^v?((?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*))$/.exec(value)?.[1]
  if (!version) throw new Error('Set RELEASE_VERSION to x.y.z or vx.y.z.')
  return version
}

export function downloadBase(settings, version) {
  const repository = settings.GITHUB_REPOSITORY
  if (!/^[\w.-]+\/[\w.-]+$/.test(repository || '')) throw new Error('Set GITHUB_REPOSITORY to owner/repository.')
  return `https://github.com/${repository}/releases/download/v${version}`
}

export function signPathEnabled(env) {
  const enabled = env.SIGNPATH_ENABLED || 'false'
  if (enabled === 'false') return false
  if (enabled !== 'true') throw new Error('SIGNPATH_ENABLED must be true or false.')
  const required = ['SIGNPATH_API_TOKEN', 'SIGNPATH_ORGANIZATION_ID', 'SIGNPATH_PROJECT_SLUG', 'SIGNPATH_SIGNING_POLICY_SLUG']
  const missing = required.filter(key => !env[key]?.trim())
  if (missing.length) throw new Error(`Missing SignPath settings: ${missing.join(', ')}`)
  return true
}

export function desktopConfig({ release, directory, inherited = process.env }) {
  const { config } = readConfig(directory)
  const env = { ...inherited }
  for (const [key, value] of Object.entries(config.desktop.app)) {
    if (!env[key]?.trim()) env[key] = value
  }
  const version = releaseVersion(inherited.RELEASE_TAG || env.RELEASE_VERSION || pkg.version)
  env.RELEASE_VERSION = version
  if (env.CARGO_TARGET_DIR) env.CARGO_TARGET_DIR = resolve(env.CARGO_TARGET_DIR)

  env.LATEST_JSON_URLS = latestUrls(
    env.LATEST_JSON_URLS?.trim() ? env.LATEST_JSON_URLS.split(',') : config.shared.LATEST_JSON_URLS, true,
  )
  const pubkey = env.TAURI_UPDATER_PUBLIC_KEY.trim()
  if (release && !pubkey) {
    throw new Error('Set TAURI_UPDATER_PUBLIC_KEY in .env.json under desktop.app or in the build environment. Use --debug for an installer without updates.')
  }
  if (pubkey) {
    // A path or an accidentally pasted private key must never be embedded in the app.
    const decoded = Buffer.from(pubkey, 'base64')
    const [comment, key] = decoded.toString().split(/\r?\n/)
    if (decoded.toString('base64') !== pubkey || !comment.startsWith('untrusted comment:') || !/^RW[A-Za-z0-9+/]{54}$/.test(key)) {
      throw new Error('Set TAURI_UPDATER_PUBLIC_KEY to the contents of the Tauri .pub file.')
    }
  }

  const signed = release && Boolean(env.TAURI_SIGNING_PRIVATE_KEY.trim())
  if (release && inherited.RELEASE_TAG && !signed) {
    throw new Error('Set TAURI_SIGNING_PRIVATE_KEY to sign a tagged release.')
  }
  const base = signed ? downloadBase(env, version) : undefined
  if (!signed) {
    delete env.TAURI_SIGNING_PRIVATE_KEY
    delete env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD
  }
  for (const key of ['APPLE_SIGNING_IDENTITY', 'APPLE_ID', 'APPLE_PASSWORD', 'APPLE_TEAM_ID']) {
    if (!release || !env[key]) delete env[key]
  }

  return {
    env, base,
    config: {
      version,
      bundle: { createUpdaterArtifacts: signed, macOS: { signingIdentity: env.APPLE_SIGNING_IDENTITY || '-' } },
      plugins: { updater: { pubkey } },
    },
  }
}
