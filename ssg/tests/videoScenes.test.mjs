import assert from 'node:assert/strict'
import { test } from 'node:test'
import { editDimensions, linkedSize, validEditSize } from '../src/features/creation/video/scenes.ts'

test('original video size only rounds odd dimensions for encoding', () => {
  for (const source of [{ width: 3840, height: 2160 }, { width: 736, height: 1280 }, { width: 180, height: 320 }]) {
    assert.deepEqual(editDimensions(source, {}), source)
  }
  assert.deepEqual(editDimensions({ width: 1921, height: 1081 }, {}), { width: 1920, height: 1080 })
})

test('changing either axis preserves proportions at larger and smaller sizes', () => {
  for (const source of [{ width: 1920, height: 1080 }, { width: 1080, height: 1920 }, { width: 360, height: 360 }, { width: 500, height: 330 }]) {
    for (const axis of ['width','height']) {
      for (const requested of [150,320,401,640,2000]) {
        const linked = linkedSize(source, axis, requested)
        const size = { width: linked.edit_width, height: linked.edit_height }
        assert.ok(validEditSize(source, size))
        assert.equal(size[axis],Math.round(requested/2)*2)
      }
    }
  }
  assert.equal(validEditSize({width:1920,height:1080},{width:640,height:400}),false)
})
