import { defineConfig, loadEnv, type CSSOptions } from 'vite'
import tailwindcss from '@tailwindcss/vite'
import react from '@vitejs/plugin-react'
import { noticePlugin } from './src/features/about/noticePlugin.mjs'
import { precompress } from './precompress.mjs'
import { themes } from './src/shared/themes'
import { themePacks } from './themePacks.mjs'
import { webVersion } from './webVersion'

// Both pages load one stylesheet. Match each page's root and its descendants
// without adding specificity or changing which element a selector targets.
const pageStyles: CSSOptions = {
  postcss: {
    plugins: [{
      postcssPlugin: 'skiff-page-styles',
      Once(root) {
        const file = root.source?.input.file
        if (!file?.endsWith('.css') || file.includes('?')) return
        const page = file.includes('@scalar') ? '.skiff-docs' : '.skiff-ui'
        const scope = `:where(${page}, ${page} *)`
        root.walkRules(rule => {
          const parent = rule.parent
          if (parent?.type === 'rule' || (parent?.type === 'atrule' && parent.name.endsWith('keyframes'))) return
          // A type or universal selector must come before the page condition.
          rule.selectors = rule.selectors.map(selector => selector.replace(/^[\w*-]*/, '$&' + scope))
        })
      },
    }],
  },
}

export default defineConfig(({ mode }) => {
  const env = loadEnv(mode, '.', ['WEB_PORT', 'VITE_', 'STUDIO_API_PORT', 'RELEASE_VERSION'])
  const port = Number(env.WEB_PORT || 5173)
  if (!Number.isInteger(port) || port < 1 || port > 65535) {
    throw new Error('WEB_PORT must be an integer between 1 and 65535.')
  }
  return {
    plugins: [react(), tailwindcss(), themePacks(themes), webVersion(env.RELEASE_VERSION), noticePlugin(), precompress()],
    css: pageStyles,
    build: {
      cssCodeSplit: false,
      rollupOptions: {
        input: { workspace: 'index.html', reference: 'reference.html' },
        output: {
          manualChunks(id) {
            // Vite replaces the import-only reference entry with the shared script tag.
            if (!id.endsWith('/reference.html')) return 'workspace'
          },
        },
      },
    },
    server: {
      port,
      strictPort: true,
      proxy: { '/api': env.VITE_API_TARGET || `http://127.0.0.1:${env.STUDIO_API_PORT || 8000}` },
    },
  }
})
