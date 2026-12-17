import { existsSync, readFileSync, readdirSync } from 'node:fs'
import { join } from 'node:path'

const fileName = 'licenses.json'
const read = path => readFileSync(path, 'utf8').trim()

// The npm tarballs omit their license file or put a second package.json in dist.
// Keep each fallback tied to the exact published version and its upstream commit.
const snapshots = {
  // npm gitHead https://github.com/tailwindlabs/headlessui/blob/2a46945675c4b52d7b73e1ed612cf70605e2b576/LICENSE
  '@headlessui/vue@1.7.23': 'headlessui-MIT.txt',
  // npm provenance https://github.com/vercel/ai/blob/e09573d2b8cf418dc03fe5f2a70ee4278ab2a864/LICENSE
  '@ai-sdk/provider-utils@5.0.88': 'vercel-ai-Apache-2.0.txt',
  // npm provenance https://github.com/scalar/scalar/blob/da0a0f469e1a115c32b37ccbc35766f1cdd8fa0b/LICENSE
  '@scalar/agent-chat@0.12.66': 'scalar-MIT.txt',
  '@scalar/schemas@0.24.0': 'scalar-MIT.txt',
  '@scalar/workspace-store@0.80.0': 'scalar-MIT.txt',
}

const workflows = [
  ['Comfy-Org / workflow_templates', 'MIT', 'ComfyUI-workflow-templates-MIT.txt', 'Comfy-Org/workflow_templates'],
]

function catalog(root, packages) {
  const { license } = JSON.parse(read(join(root, 'package.json')))
  const resources = join(root, '../api/resources/licenses')
  const apache = read(join(resources, 'Apache-2.0.txt'))
  return JSON.stringify({
    project: [{
      name: 'Skiff', identifier: license,
      text: readFileSync(join(root, '../LICENSE'), 'utf8'),
      url: 'https://github.com/kuangye-team/ky-studio',
    }],
    workflows: workflows.map(([name, identifier, file, repository]) => ({
      name, identifier, text: read(join(resources, file)), url: 'https://github.com/' + repository,
    })),
    web: packages.map(({ name, version, identifier, text }) => {
      const snapshot = snapshots[name + '@' + version]
      if (!text && snapshot) text = read(new URL('./licenses/' + snapshot, import.meta.url))
      // Some distributions only include the Apache attribution and a link to the terms.
      if (identifier === 'Apache-2.0' && text && !text.includes('END OF TERMS AND CONDITIONS')) {
        text += '\n\n' + apache
      }
      return { name, version, identifier, text, url: 'https://www.npmjs.com/package/' + name + '/v/' + version }
    }),
  })
}

// The dev server has no final bundle. Only inspect installed production dependencies.
function installedPackages(root) {
  const { packages } = JSON.parse(read(join(root, 'package-lock.json')))
  const entries = new Map()
  for (const [path, pkg] of Object.entries(packages)) {
    if (!path || pkg.dev) continue
    const dir = join(root, path)
    if (!existsSync(dir)) continue
    const { name, version, license } = JSON.parse(read(join(dir, 'package.json')))
    const file = readdirSync(dir).find(f => /^(licen[cs]e|copying)([._-]|$)/i.test(f))
    entries.set(name + '@' + version, { name, version, identifier: license, text: file && read(join(dir, file)) })
  }
  return [...entries.values()].sort((a, b) => a.name.localeCompare(b.name))
}

export function noticePlugin() {
  return {
    name: 'skiff-notices',
    config: () => ({ build: { license: { fileName } } }),
    configureServer(server) {
      const { root } = server.config
      let json
      server.middlewares.use('/' + fileName, (_, response) => {
        json ??= catalog(root, installedPackages(root))
        response.setHeader('Content-Type', 'application/json')
        response.end(json)
      })
    },
    generateBundle: {
      // Vite emits the packages used by all entry points, including the API reference.
      order: 'post',
      handler(_, bundle) {
        const asset = bundle[fileName]
        asset.source = catalog(this.environment.config.root, JSON.parse(asset.source))
      },
    },
  }
}
