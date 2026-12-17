import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { copyFileSync, existsSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { artifactNames, dist } from './desktop-artifacts.mjs'
import { releaseVersion } from './desktop-config.mjs'

const version = releaseVersion(process.env.RELEASE_TAG)
const { installer } = artifactNames(version, 'x86_64-pc-windows-msvc')
const signed = resolve(process.argv[2], installer)
const file = statSync(signed, { throwIfNoEntry: false })
if (!file?.isFile() || !file.size) throw new Error(`Missing or empty SignPath installer: ${installer}`)
const key = process.env.TAURI_SIGNING_PRIVATE_KEY
if (!key?.trim()) throw new Error('TAURI_SIGNING_PRIVATE_KEY is required.')

// Authenticode changes the bytes covered by the original Tauri signature.
rmSync(signed + '.sig', { force: true })
const cli = fileURLToPath(import.meta.resolve('@tauri-apps/cli/tauri.js'))
execFileSync(process.execPath, [cli, 'signer', 'sign', '--app-version', version, signed], {
  stdio: 'inherit',
  env: {
    ...process.env,
    TAURI_SIGNING_PRIVATE_KEY: existsSync(key) ? readFileSync(key, 'utf8') : key,
    TAURI_SIGNING_PRIVATE_KEY_PASSWORD: process.env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD || '',
  },
})
if (!readFileSync(signed + '.sig', 'utf8').trim()) throw new Error('Empty Tauri signature.')

// The publish job verifies this pair before assembling the combined manifest.
for (const suffix of ['', '.sig']) {
  const name = installer + suffix
  const output = join(dist, name)
  copyFileSync(signed + suffix, output)
  const digest = createHash('sha256').update(readFileSync(output)).digest('hex')
  writeFileSync(output + '.sha256', `${digest}  ${name}\n`)
}
