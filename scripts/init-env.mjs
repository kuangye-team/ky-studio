import { randomUUID } from 'node:crypto'
import { existsSync, linkSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { parseEnv } from 'node:util'

const root = fileURLToPath(new URL('../', import.meta.url))
const targets = [
  { file: 'api/.env.local', path: ['local', 'api'], format: 'node' },
  { file: 'ssg/.env.local', path: ['local', 'ssg'], format: 'vite' },
  { file: '.env', path: ['compose'], format: 'compose' },
]

function readJson(path) {
  try {
    return JSON.parse(readFileSync(path, 'utf8'))
  } catch (error) {
    if (error instanceof SyntaxError) throw new Error(`${path} is not valid JSON.`)
    throw error
  }
}

function merge(defaults, overrides, section = '') {
  if (overrides == null || typeof overrides !== 'object' || Array.isArray(overrides)) {
    throw new Error(`${section || '.env.json'} must be a configuration object.`)
  }
  const result = { ...defaults }
  for (const [key, value] of Object.entries(overrides)) {
    const label = section ? `${section}.${key}` : key
    if (!Object.hasOwn(defaults, key)) throw new Error(`Unknown configuration option ${label}.`)
    result[key] = typeof defaults[key] === 'object' && !Array.isArray(defaults[key])
      ? merge(defaults[key], value, label) : value
  }
  return result
}

export function latestUrls(values, desktop = false) {
  if (!Array.isArray(values) || !values.length) throw new Error('Set shared.LATEST_JSON_URLS to a list of update addresses.')
  const protocols = desktop ? ['https:'] : ['http:', 'https:']
  const urls = new Set()
  for (const value of values) {
    const url = typeof value === 'string' && !/[,#\r\n\0]/.test(value) && URL.parse(value.trim())
    if (!url || !protocols.includes(url.protocol) || url.username || url.password) {
      const protocol = desktop ? 'HTTPS' : 'HTTP or HTTPS'
      throw new Error(`LATEST_JSON_URLS must contain ${protocol} addresses without credentials or fragments.`)
    }
    urls.add(url.href)
  }
  return [...urls].join(',')
}

function validate(key, value, label) {
  if (key.endsWith('_PORT') || key === 'STUDIO_MAX_FILE_BYTES') {
    const limit = key.endsWith('_PORT') ? 65535 : Number.MAX_SAFE_INTEGER
    const number = Number(value)
    if ((typeof value !== 'number' && typeof value !== 'string') || !/^\d+$/.test(String(value)) ||
        !Number.isSafeInteger(number) || number < 1 || number > limit) {
      throw new Error(`${label} must be an integer between 1 and ${limit}.`)
    }
    return
  }
  if (typeof value !== 'string' || /[\r\n\0]/.test(value)) {
    throw new Error(`${label} must be a single line of text.`)
  }
  if (key === 'COMFYUI_MODELS_MODE' && !['ro', 'rw'].includes(value)) {
    throw new Error(`${label} must be ro or rw.`)
  }
  if (key === 'LATEST_JSON_URLS' && value.trim()) latestUrls(value.split(','))
  if (value && (key === 'COMFYUI_URL' || key === 'VITE_API_TARGET')) {
    const url = URL.parse(value)
    if (!url || !['http:', 'https:'].includes(url.protocol)) {
      throw new Error(`${label} must be an HTTP or HTTPS service URL.`)
    }
  }
}

function encode(key, value, format) {
  const raw = String(value)
  if (/^[A-Za-z0-9_./:@%+=,-]*$/.test(raw)) return raw
  if (format === 'compose') {
    // Compose interpolates double-quoted values. Double dollars denote literal dollars.
    const escaped = raw.replaceAll('\\', '\\\\').replaceAll('"', '\\"').replaceAll('$', () => '$$')
    return `"${escaped}"`
  }
  // Vite applies dotenv-expand after parsing, even to single-quoted values.
  const text = format === 'vite' ? raw.replaceAll('$', () => '\\$') : raw
  for (const quote of ["'", '"', '`', '']) {
    if (quote && text.includes(quote)) continue
    if (format === 'vite' && quote === '"' && /\\[nr]/.test(text)) continue
    const encoded = quote + text + quote
    if (parseEnv(`${key}=${encoded}\n`)[key] === text) return encoded
  }
  throw new Error(`${key} contains quotes that cannot be written to a single-line environment file. Set the variable in the process environment.`)
}

export function readConfig(directory = root) {
  const source = join(directory, '.env.json')
  const hasSource = existsSync(source)
  const defaults = readJson(join(directory, '.env.json.example'))
  const config = merge(defaults, hasSource ? readJson(source) : {})
  // Desktop credentials stay in the source file and are never rendered into dotenv files.
  for (const [key, value] of Object.entries(config.desktop.app)) {
    validate(key, value, `desktop.app.${key}`)
  }
  return { config, hasSource }
}

// With a JSON source, regenerate from defaults and explicit overrides. Without one,
// leave existing dotenv files byte-for-byte intact. Inherited values stay transient.
export function initEnv(directory = root, inherited = process.env) {
  const { config, hasSource } = readConfig(directory)
  const changes = []
  for (const { file, path, format } of targets) {
    const destination = join(directory, file)
    const existing = existsSync(destination) ? readFileSync(destination, 'utf8') : undefined
    const manual = !hasSource && existing !== undefined ? parseEnv(existing) : {}
    const lines = []
    const section = { ...path.reduce((obj, key) => obj[key], config) }
    if (format !== 'vite') section.LATEST_JSON_URLS = latestUrls(config.shared.LATEST_JSON_URLS)
    for (const [key, value] of Object.entries(section)) {
      const label = [...path, key].join('.')
      validate(key, value, label)
      // Vite and Compose can expand references in an existing hand-written file.
      // Their parser owns that expression and its runtime environment.
      const manualValue = manual[key]
      const interpolated = format !== 'node' && manualValue?.includes('$')
      const effectiveValue = inherited[key] ?? (interpolated ? value : manualValue) ?? value
      validate(key, effectiveValue, label)
      lines.push(`${key}=${encode(key, value, format)}`)
    }
    const content = lines.join('\n') + '\n'
    if ((hasSource || existing === undefined) && content !== existing) {
      changes.push({ file, destination, content, temporary: destination + '.' + randomUUID() })
    }
  }
  try {
    // Stage every file after all sections have passed validation.
    for (const item of changes) writeFileSync(item.temporary, item.content, { mode: 0o600, flag: 'wx' })
    for (const item of changes) {
      if (hasSource) renameSync(item.temporary, item.destination)
      else {
        try {
          linkSync(item.temporary, item.destination)
        } catch (error) {
          if (error.code !== 'EEXIST') throw error
        }
      }
    }
  } finally {
    for (const item of changes) rmSync(item.temporary, { force: true })
  }
  return changes.map(item => item.file)
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    const files = initEnv()
    console.log(files.length ? `Generated ${files.join(', ')}.` : 'Configuration is ready.')
  } catch (error) {
    console.error(`Configuration initialization failed. ${error.message}`)
    process.exitCode = 1
  }
}
