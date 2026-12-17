import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { fileURLToPath } from 'node:url'
import { build } from 'vite'
import { noticePlugin } from '../src/features/about/noticePlugin.mjs'

const root = fileURLToPath(new URL('../', import.meta.url))

test('release notices include the full project license, bundled dependencies and local workflow terms', async () => {
  const { output } = await build({
    root,
    configFile: false,
    logLevel: 'error',
    plugins: [noticePlugin()],
    build: {
      write: false,
      rollupOptions: { input: fileURLToPath(new URL('../node_modules/react/index.js', import.meta.url)) },
    },
  })
  const { project, web, workflows } = JSON.parse(output.find(asset => asset.fileName === 'licenses.json').source)
  assert.deepEqual(project, [{
    name: 'Skiff', identifier: 'GPL-3.0-only',
    text: readFileSync(new URL('../../LICENSE', import.meta.url), 'utf8'),
    url: 'https://github.com/kuangye-team/ky-studio',
  }])
  assert.deepEqual(web.map(entry => entry.name), ['react'])
  assert.match(web[0].text, /Copyright/)
  assert.deepEqual(workflows, [{
    name: 'Comfy-Org / workflow_templates', identifier: 'MIT',
    text: readFileSync(new URL('../../api/resources/licenses/ComfyUI-workflow-templates-MIT.txt', import.meta.url), 'utf8').trim(),
    url: 'https://github.com/Comfy-Org/workflow_templates',
  }])
})

test('a missing license is supplemented only for the verified package version', () => {
  const plugin = noticePlugin()
  const pkg = { name: '@headlessui/vue', version: '1.7.23', identifier: 'MIT' }
  const asset = { source: JSON.stringify([pkg, { ...pkg, version: '1.7.24' }]) }
  plugin.generateBundle.handler.call({ environment: { config: { root } } }, {}, { 'licenses.json': asset })
  const { web } = JSON.parse(asset.source)
  assert.match(web[0].text, /2020 Tailwind Labs/)
  assert.equal(web[1].text, undefined)
  assert.ok(web[1].url.endsWith('/1.7.24'))
})
