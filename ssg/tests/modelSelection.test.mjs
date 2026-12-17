import assert from 'node:assert/strict'
import test from 'node:test'
import { automaticRecipe, methodCandidates, modelOptions, sizeOptions } from '../src/features/creation/modelSelection.ts'

const workflow = (model_name, operation, model_parameters = '20B') => ({
  mode: 'v2v', family_id: 'minimax', series_id: 'minimax-h3', model_name, operation, model_parameters,
})

test('models sharing a series expose only their own operations and sizes', () => {
  const name = 'MiniMax H3 · Viggle Remake'
  const selected = workflow(name, 'replace_subject')
  const edit = workflow(name, 'edit_video')
  const large = workflow(name, 'replace_subject', '33B')
  const plain = workflow('MiniMax H3', 'extend_video')
  const list = [plain, selected, edit, large, { ...selected, mode: 'i2v' }, { ...selected, family_id: 'other' }]
  const { model, version, recipes } = modelOptions(list, selected)
  assert.deepEqual(model, [selected, edit, large])
  assert.deepEqual(version, [selected, edit])
  assert.deepEqual(recipes, [selected])
  assert.deepEqual(modelOptions(list, plain).version, [plain])
  assert.deepEqual(modelOptions(list, large).version, [large])
})

test('a size with a different set of operations remains reachable', () => {
  const first = { ...workflow('Wan2.2', 'first_frame', '5B'), mode: 'i2v', family_id: 'wan', series_id: 'wan2.2' }
  const ends = { ...first, operation: 'first_last_frame', model_parameters: '14B' }
  const inpaint = { ...ends, model_name: 'Wan2.2 Fun InP' }
  const { model, version } = modelOptions([first, inpaint, ends], first)
  assert.deepEqual(version, [first])
  assert.deepEqual(sizeOptions(model, '14B', first.operation), [ends])
  assert.deepEqual(sizeOptions(model, '5B', ends.operation), [first])
})

test('changing size preserves supported operations and all their weight choices', () => {
  const current = workflow('MiniMax H3', 'extend_video')
  const next = { ...current, model_parameters: '33B', spec_id: 'bf16' }
  const quantized = { ...next, spec_id: 'int8_convrot' }
  const list = [current, { ...next, operation: 'edit_video' }, next, quantized]
  assert.deepEqual(sizeOptions(list, '33B', current.operation), [next, quantized])
  assert.deepEqual(modelOptions(list, next).recipes, [next, quantized])
})

test('the edit method narrows models while preserving compatible sizes', () => {
  const first = workflow('MiniMax H3', 'edit_video')
  const outfit = workflow('MiniMax H3', 'change_outfit')
  const otherSize = workflow('MiniMax H3', 'change_outfit', '33B')
  const another = workflow('FastH3 OmniRef', 'change_outfit')
  const repair = workflow('LTX-2.5', 'restore', '22B')
  const list = [another, otherSize, outfit, repair, { ...first, mode: 'r2v', operation: 'motion_transfer' }]
  assert.deepEqual(methodCandidates(list, first, 'change_outfit'), [outfit])
  assert.deepEqual(methodCandidates(list, first, 'restore'), [repair])
  assert.deepEqual(methodCandidates(list, first, 'motion_transfer'), [])
})

test('repair and ambiguous reference inputs follow the description without another selector', () => {
  const damaged = { mode: 'v2v', repair_type: 'Damaged footage' }
  const blur = { mode: 'v2v', repair_type: 'Out of focus' }
  const repair = prompt => automaticRecipe(blur, [damaged, blur], [], prompt)
  assert.equal(repair(''), damaged)
  assert.equal(repair('scratched archive'), damaged)
  assert.equal(repair('soft focus'), blur)
  const general = { mode:'r2v', operation:'reference_media', input_slots:[{kind:'image'},{kind:'video'}] }
  const move = { mode:'r2v', operation:'motion_transfer' }
  const sample = { mode:'r2v', operation:'voice_reference' }
  const speech = { mode:'r2v', operation:'speech_driven' }
  const pair = ['video','image']
  assert.equal(automaticRecipe(general,[general,move],pair,'Follow the steps'),move)
  assert.equal(automaticRecipe(move,[general,move],pair,'Use the lighting'),general)
  assert.equal(automaticRecipe(move,[general,move],[...pair,'audio'],'Follow the steps'),general)
  assert.equal(automaticRecipe(move,[{...general,input_slots:[{kind:'image'}]},move],pair,''),move)
  assert.equal(automaticRecipe(sample,[sample,speech],['audio','image'],'in sync'),speech)
  assert.equal(automaticRecipe(speech,[sample,speech],['audio','image'],'in the voice of <Audio 1>'),sample)
})
