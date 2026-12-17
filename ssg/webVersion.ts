import type { Plugin } from 'vite'
import { version as packageVersion } from './package.json'

// A tab can outlive a deployment, including a rebuild with the same version number.
export function webVersion(tag?: string): Plugin {
  const version = tag?.replace(/^v/, '') || packageVersion
  return {
    name: 'skiff-web-version',
    config: () => ({ define: { 'import.meta.env.VITE_RELEASE_VERSION': JSON.stringify(version) } }),
    configureServer(server) {
      server.middlewares.use('/version.json', (_, response) => {
        response.setHeader('Content-Type', 'application/json')
        response.end(JSON.stringify({ version }))
      })
    },
    generateBundle: {
      order: 'post',
      handler(_, bundle) {
        const files = Object.keys(bundle)
        const scripts = files.filter(file => file.endsWith('.js'))
        const styles = files.filter(file => file.endsWith('.css'))
        if (scripts.length !== 1 || styles.length !== 1) this.error('Expected one shared script and stylesheet')
        this.emitFile({
          type: 'asset', fileName: 'version.json',
          source: JSON.stringify({ version, entry: '/' + scripts[0], style: '/' + styles[0] }),
        })
      },
    },
  }
}
