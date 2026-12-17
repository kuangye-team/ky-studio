import { gzipSync } from 'node:zlib'

/** @returns {import('vite').Plugin} */
export function precompress() {
  return {
    name: 'skiff-gzip',
    apply: 'build',
    generateBundle: {
      order: 'post',
      handler(_, bundle) {
        for (const asset of Object.values(bundle)) {
          if (!/\.(js|css|html|json|svg)$/.test(asset.fileName)) continue
          const content = asset.type === 'chunk' ? asset.code : asset.source
          const source = gzipSync(content, { level: 9 })
          if (source.length < Buffer.byteLength(content)) {
            this.emitFile({ type: 'asset', fileName: asset.fileName + '.gz', source })
          }
        }
      },
    },
  }
}
