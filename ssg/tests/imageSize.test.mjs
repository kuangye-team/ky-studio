import { test } from 'node:test'
import assert from 'node:assert/strict'
import { editDimensions } from '../src/features/creation/image/size.ts'

test('editing preserves small and odd sizes, limits large images, and optionally enlarges', () => {
  const small = { width: 503, height: 371 }
  assert.deepEqual(editDimensions(small, 1, {}), small)
  for (const mp of [1, 4, 8, 16]) {
    for (const source of [small, { width: 5120, height: 7680 }]) {
      const { width, height } = editDimensions(source, mp, { edit_size: 'maximum' })
      assert.ok(width * height <= mp * 1024 ** 2)
      assert.ok(width * height > mp * 1024 ** 2 * 0.997)
      assert.ok(Math.abs(width / height - source.width / source.height) < 0.002)
      if (source.width > 5000) assert.deepEqual(editDimensions(source, mp, {}), { width, height })
    }
  }
})

test('expansion uses only selected sides and includes them in the limit', () => {
  const expand = (expand_direction, mp = 4) => editDimensions({ width: 800, height: 600 }, mp, { image_scene: 'outpaint', expand_direction })
  assert.deepEqual(expand('horizontal'), { width: 1200, height: 600 })
  assert.deepEqual(expand('top'), { width: 800, height: 750 })
  assert.deepEqual(expand('all'), { width: 1200, height: 900 })
  const { width, height } = expand('all', 1)
  assert.ok(width * height <= 1024 ** 2)
  assert.ok(width > 1100)
})

test('image workflows have localized examples for their scenes', async () => {
  const { readFile } = await import('node:fs/promises')
  const read = path => readFile(new URL(path, import.meta.url), 'utf8')
  const labels = {
    ...JSON.parse(await read('../src/locales/metadata.zh-CN.json')),
    ...JSON.parse(await read('../src/locales/zh-CN.json')),
  }
  const catalog = JSON.parse(await read('../../shared/business/image_scenes.json'))
  for (const mode of ['t2i', 'r2i', 'i2i']) {
    const workflows = JSON.parse(await read('../../shared/business/workflows/' + mode + '.json'))
    for (const [id, workflow] of Object.entries(workflows)) {
      const profile = catalog.profiles[workflow.series]
      const scenes = mode === 't2i' ? ['text'] : catalog.groups[profile[mode]]
      for (const name of scenes) {
        const scene = catalog.scenes[name]
        assert.ok(labels[scene.name], name)
        const example = profile.examples?.[name] ?? scene.example
        assert.ok(labels[example], name)
        if (scene.pair_example) {
          assert.ok(workflow.inputs.length >= 2, id)
          assert.ok(labels[scene.pair_example])
        }
      }
    }
  }
})
