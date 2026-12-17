import assert from 'node:assert/strict'
import { test } from 'node:test'
import capabilities from '../../shared/business/capabilities.json' with { type: 'json' }
import zh from '../src/locales/zh-CN.json' with { type: 'json' }
import { editDimensions, linkedSize, validEditSize, videoExample } from '../src/features/creation/video/scenes.ts'

const example = (operation, kinds = [], translate = text => text) =>
  videoExample({ operation, series_id: 'minimax-h3', input_slots: [{ kind: 'image' }] }, kinds, translate)

test('each prompt-driven video method has an editable, localized example', () => {
  for (const mode of capabilities.filter(m => m.kind === 'video')) {
    for (const op of Object.keys(mode.operations)) {
      if (op === 'upscale') {
        assert.equal(example(op), '')
        continue
      }
      assert.ok(example(op).length, op)
      assert.ok(example(op, [], key => zh[key]), op)
    }
  }
})

test('reference examples only mention attached kinds and number them independently', () => {
  const mixed = example('reference_media', ['video', 'image', 'audio', 'image'])
  for (const tag of ['Picture 1', 'Picture 2', 'Audio 1', 'Video 1']) assert.ok(mixed.includes('<' + tag + '>'))
  assert.doesNotMatch(example('reference_media', ['audio']), /Picture|Video/)
})

test('editing fits both orientations, respects the short edge and only enlarges on request', () => {
  const h3 = { side: 832, short_side: 480, seconds: 14 }
  assert.deepEqual(editDimensions(320, 180, h3, {}), { width: 320, height: 180 })
  assert.deepEqual(editDimensions(180, 320, h3, { edit_size: 'maximum' }), { width: 468, height: 832 })
  assert.deepEqual(editDimensions(1920, 1080, h3, {}), { width: 832, height: 468 })
  assert.deepEqual(editDimensions(900, 900, h3, {}), { width: 480, height: 480 })
  assert.deepEqual(editDimensions(2048, 1024, { side: 1280, seconds: 10 }, {}), { width: 1280, height: 640 })
})

test('repair and masked edits describe the desired result', () => {
  const sample = (operation, repair_type) => videoExample({ operation, series_id: 'ltx-2.5', input_slots: [], repair_type }, [], key => zh[key])
  assert.ok(sample('restore', 'Out of focus'))
  assert.notEqual(sample('restore', 'Out of focus'), sample('restore', 'Damaged footage'))
  assert.ok(sample('change_outfit'))
  assert.doesNotMatch(sample('change_outfit'), /<Picture|<Video/)
})

test('outfit examples follow the connected picture and removal uses the prompt', () => {
  const workflow = { operation: 'change_outfit', series_id: 'minimax-h3', min_inputs: 1 }
  const example = kinds => videoExample(workflow, kinds, key => zh[key])
  assert.doesNotMatch(example(['video']), /Picture/)
  assert.match(example(['image','video']), /<Picture 1>/)
  assert.match(example(['image','video']), /<Video 1>/)
  assert.match(videoExample({operation:'erase', series_id:'ltx-2.5'}, ['video'], key => zh[key]), /<Video 1>/)
})

test('changing either axis respects the long edge and short edge including portrait video', () => {
  for (const source of [{ width: 1920, height: 1080 }, { width: 1080, height: 1920 }, { width: 360, height: 360 }, { width: 500, height: 330 }]) {
    const max = editDimensions(source.width,source.height,{side:832,short_side:480},{edit_size:'maximum'})
    for (const axis of ['width','height']) {
      for (const requested of [150,320,401,640,2000]) {
        const linked = linkedSize(source, max, axis, requested)
        const size = { width: linked.edit_width, height: linked.edit_height }
        assert.ok(validEditSize(source,max,size))
        assert.equal(size[axis],Math.min(max[axis],Math.round(requested/2)*2))
      }
    }
  }
  assert.equal(validEditSize({width:1920,height:1080},{width:832,height:468},{width:640,height:400}),false)
})
