import assert from 'node:assert/strict'
import { readdir, readFile } from 'node:fs/promises'
import test from 'node:test'
import { themes } from '../src/shared/themes.ts'
import { buildThemePack } from '../themePacks.mjs'

test('theme packs are reproducible and every CSS image matches its source bytes', async () => {
  const styles = new URL('../src/shared/styles/', import.meta.url)
  const css = (await Promise.all((await readdir(styles)).filter(name => name.endsWith('.css'))
    .map(name => readFile(new URL(name, styles), 'utf8')))).join('\n')
  const references = new Set(Array.from(css.matchAll(/var\((--art-[\w-]+), none\)/g), match => match[1]))
  const artwork = new Set()
  for (const { id } of themes) {
    const directory = new URL(`../src/assets/themes/${id}/`, import.meta.url)
    const { bytes, files } = await buildThemePack(id)
    assert.deepEqual((await buildThemePack(id)).bytes, bytes)
    const names = (await readdir(directory)).filter(name => !name.startsWith('.'))
    assert.equal(Object.keys(files).length, names.length)
    for (const filename of names) {
      const [name, extension] = filename.split('.')
      const [start, end, type] = files[name]
      assert.equal(type, extension === 'svg' ? 'image/svg+xml' : 'image/webp')
      assert.deepEqual(Buffer.from(bytes.subarray(start, end)), await readFile(new URL(filename, directory)))
      artwork.add(`--art-${id}-${name}`)
    }
  }
  assert.deepEqual(references, artwork)
})
