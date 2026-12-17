import { readdir, readFile } from 'node:fs/promises'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { Uint8ArrayReader, Uint8ArrayWriter, ZipReader, ZipWriter } from '@zip.js/zip.js'
import { normalizePath } from 'vite'

const root = fileURLToPath(new URL('./src/assets/themes/', import.meta.url))
const moduleId = 'virtual:theme-packs'

export async function buildThemePack(id) {
  const directory = join(root, id)
  const names = (await readdir(directory)).filter(name => /\.(webp|svg)$/.test(name)).sort()
  if (!names.includes('preview.webp')) throw new Error(`Missing theme preview: ${id}`)

  // Stable order and dates keep the asset hash unchanged between builds.
  const writer = new ZipWriter(new Uint8ArrayWriter(), {
    level: 0, useWebWorkers: false, extendedTimestamp: false, lastModDate: new Date(2000, 0, 1),
  })
  for (const name of names) {
    await writer.add(name, new Uint8ArrayReader(await readFile(join(directory, name))))
  }
  const bytes = await writer.close()

  // Validate the ZIP once here so the browser can slice each image directly.
  const files = {}
  const reader = new ZipReader(new Uint8ArrayReader(bytes), { useWebWorkers: false, checkSignature: true })
  try {
    for (const entry of await reader.getEntries()) {
      const { filename } = entry
      const [name, extension] = filename.split('.')
      if (entry.compressionMethod !== 0 || !/^[a-z][a-z0-9-]*\.(webp|svg)$/.test(filename) || Object.hasOwn(files, name)) {
        throw new Error(`Invalid theme artwork: ${id}/${filename}`)
      }
      await entry.arrayBuffer()
      const start = entry.localDirectory.dataOffset
      files[name] = [start, start + entry.uncompressedSize, extension === 'svg' ? 'image/svg+xml' : 'image/webp']
    }
  } finally {
    await reader.close()
  }
  return { bytes, files }
}

/** @returns {import('vite').Plugin} */
export function themePacks(themes) {
  let devPacks
  return {
    name: 'skiff-theme-packs',
    configureServer(server) {
      devPacks = new Map()
      server.middlewares.use((req, res, next) => {
        const bytes = devPacks.get(req.url)
        if (!bytes) return next()
        res.writeHead(200, { 'Content-Type': 'application/zip', 'Cache-Control': 'no-store' })
        res.end(bytes)
      })
    },
    resolveId(id) {
      if (id === moduleId) return '\0' + id
    },
    async load(id) {
      if (id !== '\0' + moduleId) return
      const definitions = await Promise.all(themes.map(async ({ id }) => {
        if (!devPacks) this.addWatchFile(join(root, id))
        const { bytes, files } = await buildThemePack(id)
        const name = id + '.zip'
        let url
        if (devPacks) {
          const path = '/assets/' + name
          devPacks.set(path, bytes)
          url = JSON.stringify(path)
        } else {
          const ref = this.emitFile({ type: 'asset', name, source: bytes })
          url = `import.meta.ROLLUP_FILE_URL_${ref}`
        }
        return `${JSON.stringify(id)}:{url:${url},size:${bytes.length},files:${JSON.stringify(files)}}`
      }))
      return `export const themePacks = {${definitions.join(',')}}`
    },
    async handleHotUpdate({ file, server }) {
      if (file.startsWith(normalizePath(root)) && /\.(webp|svg)$/.test(file)) await server.restart()
    },
  }
}
