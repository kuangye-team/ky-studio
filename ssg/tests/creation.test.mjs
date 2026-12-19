import assert from 'node:assert/strict'
import test from 'node:test'
import { load } from './load.mjs'
import cases from '../../shared/tests/parameter-schema.json' with { type: 'json' }
import recipes from '../../shared/business/workflows/r2v.json' with { type: 'json' }
import soundRecipes from '../../shared/business/workflows/tts.json' with { type: 'json' }
import engines from '../../shared/business/engine_models.json' with { type: 'json' }
import imageScenes from '../../shared/business/image_scenes.json' with { type: 'json' }

const { accepts, inputProps } = await load('features/creation/parameterSchema')
const { initialSelection, selectVoiceVersion, selectWorkflow, expandMenu } = await load('features/creation/workflowSelection')
const { methodCandidates } = await load('features/creation/modelSelection')
const { inheritParameters, settingsFor } = await load('features/creation/parameterPolicy')
const { activeValues, fileOverrides, jobPayload } = await load('features/creation/payload')
const { initialMedia, bindInputs, fitImages, visibleSlots } = await load('features/creation/inputBinding')
const { validateCreation } = await load('features/creation/validation')
const format = (key, values) => key.replace(/{{(\w+)}}/g, (_, name) => values[name])
const workflow = (defaults, overrides = {}) => ({
  id: 'test', model_name: 'Test', kind: 'video', mode: 'i2v', operation: 'first_frame', defaults,
  parameter_schema: Object.fromEntries(Object.entries(defaults).map(([key, value]) => [key,
    typeof value === 'string'
      ? { type: 'string', default: value, choices: overrides.choices?.[key], max_length: 16000 }
      : { type: 'number', default: value, min: 0, step: 0, ...overrides.limits?.[key] },
  ])),
  parameters: Object.keys(defaults), min_inputs: 0, max_inputs: 0, input_slots: [], ...overrides,
})

test('MiniMax H3 automatic motion transfer drops fractional seconds only for the whole-second recipe', () => {
  const models = ['minimax-h3', 'minimax-h3-move'].map(id => {
    const spec = recipes[id]
    return workflow({ duration: 5, seed: -1 }, {
      id, series_id: spec.series, model_parameters: spec.model_parameters, mode: 'r2v',
      operation: spec.operation, limits: spec.parameters,
      input_slots: spec.references ? Object.keys(spec.references.sockets).map(kind => ({ kind })) : spec.inputs,
    })
  })
  const media = [{ kind: 'video' }, { kind: 'image' }]
  const select = prompt => selectWorkflow(models, { mode: 'r2v', selected: models[0].id, materials: media, prompt })
  const motion = select('Follow the steps')
  const general = select('Use the lighting')
  assert.equal(motion.workflow.operation, 'motion_transfer')
  assert.equal(general.workflow.operation, 'reference_media')
  const settings = { workflowId: motion.workflow.id, values: { duration: 5.5, seed: 42 }, editing: true }
  const valuesFor = ({ workflow, variants }) => activeValues(workflow, settingsFor(workflow, variants, settings))
  assert.deepEqual(valuesFor(general), { duration: 5, seed: 42 })
  assert.equal(valuesFor(motion).duration, 5.5)
  settings.values.duration = 7
  assert.equal(valuesFor(general).duration, 7)
})

test('a fresh page prefers the operation default but keeps the menu, drafts and saved precision', () => {
  const image = (id, spec, preferred = false) => workflow({}, {
    id: 't2i/' + id + '@' + spec, mode: 't2i', kind: 'image', operation: 'text_to_image',
    series_id: id, spec_id: spec, default_spec: 'bf16', operation_default: preferred,
  })
  const qwen = image('qwen-image-2.1', 'bf16')
  const compact = image('flux-2-klein-4b', 'int8_convrot')
  const flux = image('flux-2-klein-4b', 'bf16', true)
  const models = [qwen, compact, flux]
  const context = { mode: 't2i', materials: [], prompt: '' }
  const fresh = selectWorkflow(models, context)
  assert.equal(fresh.workflow, flux)
  assert.deepEqual(fresh.options, [qwen, compact, flux])
  const restore = (draft, saved) => selectWorkflow(models, { ...context, ...initialSelection(draft, saved) }).workflow
  assert.equal(restore(undefined, { workflow_id: compact.id }), compact)
  assert.equal(restore({ workflow_id: qwen.id }, { workflow_id: compact.id }), qwen)
  assert.equal(restore(undefined, { workflow_id: 'removed' }), flux)
  assert.equal(selectWorkflow([qwen, compact], context).workflow, qwen)
})

test('a motion transfer default only applies when that operation is selected', () => {
  const model = (id, operation, preferred = false) => workflow({}, {
    id, series_id: id, mode: 'r2v', operation, operation_default: preferred,
  })
  const mixed = model('mixed', 'reference_media')
  const move = model('move', 'motion_transfer')
  const wan = model('wan', 'motion_transfer', true)
  const choose = intent => selectWorkflow([mixed, move, wan], {
    mode: 'r2v', materials: [], prompt: '', intent,
  }).workflow
  assert.equal(choose(), mixed)
  assert.equal(choose('motion_transfer'), wan)
})

test('restored settings respect types, choices, bounds and decimal steps relative to the minimum', () => {
  const model = workflow({ duration: 2, frames: 9, quality: 'fast', width: 64, seed: -1 }, {
    limits: { duration: { min: 0.1, step: 0.1 }, frames: { min: 9, max: 93, step: 4 }, width: { min: 32, max: 128, step: 32 } },
    choices: { quality: ['fast'] },
  })
  const values = { duration: 0.3, frames: 13, width: 160, quality: 'removed', seed: '3', unknown: 1 }
  const remembered = { workflow_id: model.id, operation: model.operation, params: values }
  const { settings } = initialSelection(undefined, remembered)
  assert.deepEqual(settingsFor(model, [], settings), { duration: 0.3, frames: 13 })
  const draft = initialSelection({ workflow_id: model.id, params: { frames: 12, duration: 0 } }, remembered)
  assert.deepEqual(settingsFor(model, [], draft.settings), {})
  assert.deepEqual(initialSelection({ operation: 'last_frame' }, remembered).settings.values, {})
  assert.deepEqual(settingsFor(model, [], { workflowId: model.id, values: { width: '' }, editing: true }), { width: '' })
})

test('manual precision changes keep compatible settings and quality changes map matching resolution presets', () => {
  const current = workflow({ duration: 5, width: 896, height: 512 }, {
    base_workflow_id: 'fast', quality: 'Fast',
    resolution_presets: [{ name: '16:9', tier: 'small', width: 896, height: 512 }],
  })
  const values = { duration: 6.5, width: 896, height: 512 }
  const other = { ...current, id: 'other', parameter_schema: { ...current.parameter_schema, duration: { type: 'integer', min: 1, step: 1 } } }
  assert.deepEqual(inheritParameters(current, other, values, values), { width: 896, height: 512 })
  const standard = workflow({ resolution: 'large', aspect_ratio: 'source', duration: 5 }, {
    quality: 'Standard', resolution_presets: [{ name: '16:9', tier: 'small', value: 'wide' }],
  })
  assert.deepEqual(inheritParameters(current, standard, values, values),
    { duration: 6.5, aspect_ratio: 'wide', resolution: 'small' })
})

test('a custom video size survives model changes when proportions match', () => {
  const values = { edit_size: 'custom', edit_width: 960, edit_height: 540 }
  const model = workflow(values, { mode: 'v2v', edit_video: { seconds: 14 } })
  const source = { width: 1920, height: 1080 }
  assert.deepEqual(inheritParameters(model, model, values, values, source), values)
  const next = { ...model, edit_video: { seconds: 5 } }
  assert.deepEqual(inheritParameters(model, next, values, values, source), values)
  const portrait = { width: 1080, height: 1920 }
  assert.equal(inheritParameters(model, next, values, values, portrait).edit_size, 'original')
})

test('reference images use the selected model’s default scene when switching models or reopening a draft', () => {
  const model = series => {
    const scenes = imageScenes.groups[imageScenes.profiles[series].r2i]
    return workflow({ image_scene: scenes[0], seed: 1 }, {
      id: series, series_id: series, kind: 'image', mode: 'r2i', operation: 'reference_image',
      choices: { image_scene: scenes },
    })
  }
  const style = model('krea-2')
  const general = model('flux-2-klein')
  const params = inheritParameters(style, general, {}, activeValues(style, {}))
  assert.equal(activeValues(general, params).image_scene, 'reference')
  const saved = { workflowId: general.id, values: { image_scene: 'sketch', seed: 42 } }
  assert.deepEqual(activeValues(general, settingsFor(general, [], saved)), { image_scene: 'reference', seed: 42 })
  assert.equal(activeValues(style, {}).image_scene, 'style')
})

test('image to video defaults to both frames and only offers the three frame layouts', () => {
  const first = workflow({}, { id: 'first', series_id: 'wan', model_parameters: '5B' })
  const both = { ...first, id: 'both', operation: 'first_last_frame', model_parameters: '14B', operation_default: true }
  const other = { ...both, id: 'other', series_id: 'ltx', operation_default: false }
  const last = { ...first, id: 'last', series_id: 'minimax', operation: 'last_frame' }
  const storyboard = { ...last, id: 'storyboard', operation: 'storyboard' }
  const keyframes = { ...other, id: 'keyframes', operation: 'keyframes' }
  const models = [first, other, both, last, storyboard, keyframes]
  const context = { mode: 'i2v', materials: [], prompt: '' }
  const initial = selectWorkflow(models, context)
  assert.equal(initial.activeMethod, 'first_last_frame')
  assert.equal(initial.workflow, both)
  assert.deepEqual(initial.options, [first, other, both, last])
  assert.deepEqual(initial.modelWorkflows, [other, both])
  assert.deepEqual(methodCandidates(initial.options, first, 'first_last_frame'), [both])
  assert.deepEqual(methodCandidates(initial.options, both, 'last_frame'), [last])
  assert.equal(selectWorkflow(models, { ...context, intent: 'first_frame' }).workflow, first)
  assert.equal(selectWorkflow(models, { ...context, selected: last.id }).workflow, last)
  for (const { id, operation } of [storyboard, keyframes]) {
    assert.equal(selectWorkflow(models, { ...context, selected: id, intent: operation }).workflow, both)
  }
})

test('image editing offers every available method before narrowing the models', () => {
  const model = series => workflow({ image_scene: 'edit' }, {
    id: series, series_id: series, kind: 'image', mode: 'i2i', operation: 'edit_image',
    choices: { image_scene: imageScenes.groups[imageScenes.profiles[series].i2i] },
  })
  const moss = model('moss-image')
  const qwen = model('qwen-image')
  const mini = model('minimax-h3-image')
  const models = [moss, qwen, mini]
  const select = (selected, image_scene) => selectWorkflow(models, {
    mode: 'i2i', materials: [], prompt: '', selected: selected.id,
    settings: { workflowId: selected.id, values: { image_scene } },
  })
  const general = select(moss, 'edit')
  assert.deepEqual(general.modelWorkflows, models)
  assert.deepEqual(methodCandidates(general.options, moss, 'outfit'), [moss])
  assert.deepEqual(methodCandidates(general.options, qwen, 'pose'), [])
  assert.deepEqual(methodCandidates(general.options, moss, 'outpaint'), [qwen, mini])
  const restored = select(qwen, 'outpaint')
  assert.equal(restored.activeMethod, 'outpaint')
  assert.deepEqual(restored.modelWorkflows, [qwen, mini])
  assert.deepEqual(methodCandidates(restored.options, qwen, 'edit'), [qwen])
  const params = { image_scene: restored.activeMethod }
  const values = activeValues(qwen, params)
  assert.equal(inheritParameters(qwen, mini, params, values).image_scene, 'outpaint')
  assert.equal(jobPayload(qwen, 'Edit', [], values).params.image_scene, 'outpaint')
  assert.equal(select(moss, 'outpaint').activeMethod, 'edit')
})

test('image edits reserve the original slot and preserve the order of repeated reference roles', () => {
  const original = { role: 'source_image', asset_id: 'a' }
  const refs = ['b', 'c'].map(asset_id => ({ role: 'reference_image', asset_id }))
  const model = workflow({}, { kind: 'image', mode: 'i2i', max_inputs: 2 })
  const media = initialMedia('i2i', [original, ...refs])
  const trimmed = fitImages(media, model)
  assert.deepEqual(bindInputs(model, trimmed, [], format, 'en').inputs, [original, refs[0]])
  assert.deepEqual(media.references, ['b', 'c'])
})

test('mixed references retain their order, flag missing assets and reject unsupported media', () => {
  const model = workflow({}, { mode: 'r2v', min_inputs: 1, max_inputs: 3, reference_limits: { image: 2, video: 1 },
    input_slots: [{ role: 'picture', kind: 'image' }, { role: 'clip', kind: 'video' }] })
  const assets = [{ id: 'v', kind: 'video' }, { id: 'i', kind: 'image' }]
  const media = initialMedia('r2v', [], ['v', 'i'])
  const bind = items => bindInputs(model, media, items, format, 'en')
  assert.deepEqual(bind(assets).inputs, [{ role: 'clip', asset_id: 'v' }, { role: 'picture', asset_id: 'i' }])
  assert.match(bind(assets.slice(1)).referenceIssue, /missing/)
  assert.match(bind([assets[0], { id: 'a', kind: 'audio' }]).referenceIssue, /does not support/)
})

test('upscaling from the library selects a video edit and sends only the original clip', () => {
  const original = { role: 'source_video', asset_id: 'clip' }
  const edit = workflow({ duration: 5 }, { id: 'edit', mode: 'v2v', operation: 'edit_video' })
  const upscale = workflow({}, {
    id: 'upscale', mode: 'v2v', capability: 'video.edit', operation: 'upscale', prompt_required: false,
    min_inputs: 1, max_inputs: 1, input_slots: [{ role: original.role, kind: 'video' }],
  })
  const draft = { operation: 'upscale', inputs: [original] }
  const remembered = { workflow_id: edit.id, operation: edit.operation, params: edit.defaults }
  const selected = selectWorkflow([edit, upscale], {
    ...initialSelection(draft, remembered), mode: 'v2v', intent: draft.operation, materials: [], prompt: '',
  })
  assert.equal(selected.activeMethod, 'upscale')
  assert.deepEqual(selected.modelWorkflows, [upscale])
  const media = initialMedia('v2v', draft.inputs)
  const { inputs } = bindInputs(selected.workflow, media, [], format, 'en')
  const request = jobPayload(selected.workflow, 'Old edit', inputs, {})
  assert.deepEqual(request, {
    workflow_id: upscale.id, capability: 'video.edit', operation: 'upscale', prompt: '', inputs: [original], params: {},
  })
})

test('video edits bind only the declared slots in order and still require a prompt with a picture', () => {
  const edit = workflow({}, { mode: 'v2v', operation: 'change_outfit', min_inputs: 1, max_inputs: 2,
    input_slots: [{ role: 'source_video', kind: 'video' }, { role: 'outfit_reference', kind: 'image' }] })
  const media = initialMedia('v2v', [{ role: 'outfit_reference', asset_id: 'i' }, { role: 'source_video', asset_id: 'v' }])
  assert.deepEqual(visibleSlots(edit), edit.input_slots)
  const { inputs } = bindInputs(edit, media, [], format, 'en')
  assert.deepEqual(inputs.map(i => i.asset_id), ['v', 'i'])
  const request = jobPayload(edit, ' ', inputs, {})
  assert.match(validateCreation(edit, request, { references: { items: [] } }, format, format).message, /prompt/)
})

test('sound generation filters speech and effects models and restores the selected operation', () => {
  const models = Object.entries(soundRecipes).map(([name, recipe]) => workflow({}, {
    id: 'tts/' + name, kind: 'audio', mode: 'tts', capability: 'audio.generate', series_id: recipe.series,
    operation: recipe.operation,
  }))
  const context = { mode: 'tts', materials: [], prompt: '' }
  const speech = selectWorkflow(models, context)
  assert.equal(speech.activeMethod, 'text_to_speech')
  assert.deepEqual(speech.modelWorkflows, models.filter(w => w.operation === 'text_to_speech'))
  const effects = selectWorkflow(models, { ...context, intent: 'text_to_audio' })
  assert.equal(effects.workflow.id, 'tts/stable-audio-3-small-sfx')
  assert.deepEqual(effects.modelWorkflows, methodCandidates(speech.options, speech.workflow, 'text_to_audio'))
  assert.deepEqual(methodCandidates(effects.options, effects.workflow, 'text_to_speech'), speech.modelWorkflows)
  const remembered = initialSelection(undefined, { workflow_id: effects.workflow.id, operation: 'text_to_audio' })
  const restored = selectWorkflow(models, { ...context, ...remembered })
  assert.equal(restored.activeMethod, 'text_to_audio')
  assert.equal(jobPayload(restored.workflow, 'Footsteps', [], {}).operation, 'text_to_audio')
})

test('hidden audio text stays in drafts but never leaks into requests', () => {
  const model = workflow({}, { mode: 'tts', kind: 'audio' })
  const params = inheritParameters(model, model, { voice_description: 'warm' }, {})
  assert.equal(params.voice_description, 'warm')
  const values = activeValues(model, params)
  const request = jobPayload(model, ' hello ', [], values)
  assert.deepEqual(request.params, {})
  assert.equal(request.prompt, 'hello')
})

test('the API example and submission include only active file overrides, including explicit resets', () => {
  const model = workflow({}, {
    files: [{ id: 'main' }, { id: 'encoder' }], optional_models: [{ id: 'style' }], voice_model: { id: 'voice' },
  })
  const edited = { main: 'model', encoder: 'sub/encoder.safetensors', style: '', voice: 'new', hidden: 'other' }
  const changes = fileOverrides(model, edited, { main: 'model', style: 'lora' })
  const request = jobPayload(model, 'Test', [], {}, changes)
  assert.deepEqual(request.file_paths, { encoder: 'sub/encoder.safetensors', style: '', voice: 'new' })
  assert.equal('file_paths' in jobPayload(model, 'Test', [], {}, {}), false)
})

test('validation catches missing positions and unknown references in both prompt fields', () => {
  const model = workflow({ negative_prompt: '' }, { min_inputs: 1, input_slots: [
    { role: 'first', label: 'First frame' }, { role: 'last', label: 'Last frame' },
  ] })
  const context = { references: { items: [{ label: '@image1', asset: { kind: 'image' } }] } }
  const check = (role, prompt, negative) => validateCreation(model,
    jobPayload(model, prompt, [{ role, asset_id: 'a' }], { negative_prompt: negative }), context, format, format)
  assert.match(check('last', 'A tree', '').message, /First frame/)
  assert.match(check('first', '@image2', '').message, /@image2/)
  assert.match(check('first', '@image1', '@image3').message, /@image3/)
  assert.equal(check('first', '@image1', ''), undefined)
})

test('editing checks the selected frame against both the source and requested duration', () => {
  const model = workflow({ duration: 3, frame_time: 1 }, { mode: 'v2v', edit_video: { seconds: 10 } })
  const check = (frame_time, seconds) => validateCreation(model,
    jobPayload(model, 'Edit', [], { duration: 3, frame_time }), { references: { items: [] }, videoSource: { seconds } }, format, format)
  assert.match(check(2, 2).message, /Choose a frame/)
  assert.match(check(3, 4).message, /Choose a frame/)
  assert.equal(check(1.5, 2), undefined)
})

test('schema rules agree across restoration, form controls and submission', () => {
  for (const { key, rule, valid, invalid } of cases) {
    const model = workflow({ [key]: rule.default }, { parameter_schema: { [key]: rule } })
    const props = inputProps(rule)
    if (rule.type !== 'string') {
      assert.equal(props.min, rule.min)
      assert.equal(props.max, rule.max)
      assert.equal(props.step, rule.step || 'any')
    }
    for (const value of [...valid, ...invalid]) {
      const allowed = valid.includes(value)
      const values = { [key]: value }
      assert.equal(accepts(rule, value), allowed)
      assert.deepEqual(settingsFor(model, [], { workflowId: model.id, values }), allowed ? values : {})
      const issue = validateCreation(model, jobPayload(model, 'Test', [], values), { references: { items: [] } }, format, format)
      assert.equal(!issue, allowed, key + '=' + value)
    }
  }
})

function voiceModel(id) {
  const engine = engines[id]
  const options = Object.entries(engine.options).map(([value, option]) => ({ value, ...option }))
  return { id, default: engine.default, value: engine.default, options }
}

test('Qwen3-TTS CustomVoice switches sizes without sending unsupported instructions or resetting the speaker', () => {
  const recipe = soundRecipes['qwen3-tts']
  const voice = voiceModel(recipe.engine_model.set)
  const template = workflow({ speaker: 'Vivian', voice_description: '' }, {
    mode: 'tts', kind: 'audio', hint: recipe.hint, voice_model: voice, files: [], optional_models: [],
    choices: { speaker: Object.keys(recipe.parameters.speaker.choices) },
  })
  const draft = { speaker: 'Ryan', voice_description: 'Speak softly.' }
  const small = selectVoiceVersion(template, '0.6b')
  assert.equal(small.model_parameters, '0.6B')
  assert.equal(small.voice_model.value, '0.6b')
  assert.equal(small.hint, 'Choose a preset voice.')
  assert.deepEqual(small.parameters, ['speaker'])
  const request = jobPayload(small, 'Hello.', [], activeValues(small, draft))
  assert.deepEqual(request.params, { speaker: 'Ryan' })
  assert.deepEqual(fileOverrides(small, { [voice.id]: '0.6b' }), { [voice.id]: '0.6b' })
  assert.equal(validateCreation(small, request, { references: { items: [] } }, format, format), undefined)
  request.params.speaker = 'Unavailable'
  assert.equal(validateCreation(small, request, { references: { items: [] } }, format, format).group, 'output')

  const full = selectVoiceVersion(template)
  assert.equal(full.model_parameters, '1.7B')
  assert.equal(full.hint, recipe.hint)
  assert.deepEqual(activeValues(full, draft), draft)
})

test('Qwen3-TTS Base retains the optional transcript for both sizes', () => {
  const template = workflow({ reference_text: '' }, {
    mode: 'vc', kind: 'audio', voice_model: voiceModel('qwen3-tts-base'),
  })
  for (const version of ['0.6b', '1.7b']) {
    const model = selectVoiceVersion(template, version)
    assert.equal(model.model_parameters, version.toUpperCase())
    assert.deepEqual(activeValues(model, {}), { reference_text: '' })
    assert.deepEqual(activeValues(model, { reference_text: 'Hello.' }), { reference_text: 'Hello.' })
  }
})

test('a mode menu expands compact variants without changing the operation default', () => {
  const menu = expandMenu([
    { id: 't2i/model', mode: 't2i', operation: 'text_to_image', operation_default: true, default_spec: 'int8',
      variants: [{ spec_id: 'bf16', preferred_for_bit: 16 }, { spec_id: 'int8', preferred_for_bit: 8 }, { spec_id: 'q4' }],
      input_slots: [] },
    { id: 't2i/standalone', mode: 't2i', operation: 'text_to_image', variants: [], input_slots: [] },
  ])
  assert.deepEqual(menu.map(w => w.id), ['t2i/model@bf16', 't2i/model@int8', 't2i/model@q4', 't2i/standalone'])
  assert.deepEqual(menu.filter(w => w.operation_default).map(w => w.id), ['t2i/model@int8'])
  const context = { mode: 't2i', prompt: '', materials: [] }
  assert.equal(selectWorkflow(menu, context).workflow.id, 't2i/model@int8')
  assert.equal(selectWorkflow(menu, { ...context, selected: 't2i/model@q4' }).workflow.id, 't2i/model@q4')
})
