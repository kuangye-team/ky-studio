import assert from 'node:assert/strict'
import test from 'node:test'
import { readFile } from 'node:fs/promises'
import { load } from './load.mjs'
import catalog from '../../shared/business/image_scenes.json' with { type: 'json' }
import themes from '../../shared/business/locales/examples/themes.json' with { type: 'json' }
import video from '../../shared/business/locales/examples/video.json' with { type: 'json' }
import cues from '../../shared/business/locales/video.json' with { type: 'json' }
import capabilities from '../../shared/business/capabilities.json' with { type: 'json' }
import zh from '../src/locales/zh-CN.json' with { type: 'json' }
import metadata from '../src/locales/metadata.zh-CN.json' with { type: 'json' }

const { promptExamples, themeForPrompt } = await load('features/creation/prompt/examples')
const { parseMentions } = await load('features/creation/references/mentions')
const { automaticRecipe } = await load('features/creation/modelSelection')
const { shotPrompt } = await load('features/creation/video/shotPrompt')
const { initialPrompts, initialSelection, selectWorkflow } = await load('features/creation/workflowSelection')
const { resultActions } = await load('features/assets/assetActions')
const { initialMedia, bindInputs } = await load('features/creation/inputBinding')

const models = []
for (const { id: mode, kind } of capabilities.filter(m => m.kind !== 'audio')) {
  const recipes = JSON.parse(await readFile(new URL('../../shared/business/workflows/' + mode + '.json', import.meta.url)))
  for (const [id, entry] of Object.entries(recipes)) {
    const spec = { ...recipes[entry.template], ...entry }
    const slots = spec.references ? Object.keys(spec.references.sockets).map(kind => ({ kind, role: 'reference_' + kind }))
      : spec.inputs ?? []
    models.push({
      id: mode + '/' + id, mode, kind, series_id: spec.series, operation: spec.operation, input_slots: slots,
      min_inputs: spec.min_inputs ?? (spec.references ? 1 : slots.length),
      reference_limits: spec.references && Object.fromEntries(Object.entries(spec.references.sockets).map(([key, socket]) => [key, socket.max])),
      max_inputs: spec.references?.max_inputs ?? slots.length,
      parameters: Object.keys(spec.parameters ?? {}), repair_type: spec.repair_type, multishot: spec.multishot,
    })
  }
}

function localized(workflow, scene, kinds, multishot = false) {
  const label = [workflow.id, scene, kinds].join(' ')
  const english = promptExamples(workflow, scene, kinds, 'en', multishot)
  const chinese = promptExamples(workflow, scene, kinds, 'zh-CN', multishot)
  for (const group of [english, chinese]) {
    assert.equal(group.length, 6, label)
    assert.equal(new Set(group.map(e => e.text)).size, 6, label)
    const finalLevel = ['i2i', 'v2v'].includes(workflow.mode) && workflow.operation !== 'extend_video' ? 'Precise edit' : 'Cinematic'
    for (const level of ['Starter', 'More detail', finalLevel]) {
      const pair = group.filter(e => e.level === level)
      assert.deepEqual(pair.map(e => e.story), ['soda', 'train'], label)
      assert.ok(zh[level])
    }
    for (const story of Object.keys(themes.stories)) {
      const versions = group.filter(e => e.story === story)
      assert.deepEqual(versions.map(e => e.theme), Object.values(themes.stories[story].levels), label)
      const [short, detail, cinema] = versions.map(e => e.text.length)
      assert.ok(short < detail && detail < cinema, label + ' ' + story)
    }
  }
  assert.deepEqual(english.map(e => e.theme), chinese.map(e => e.theme), label)
  const counts = kind => kinds.filter(k => k === kind).length
  for (const [index, en] of english.entries()) {
    const cn = chinese[index]
    assert.equal(en.title, themes.stories[en.story].title.en)
    assert.equal(cn.title, themes.stories[cn.story].title['zh-CN'])
    assert.match(cn.text, /\p{Script=Han}/u)
    const newFootage = workflow.kind === 'video' && (workflow.mode !== 'v2v' || workflow.operation === 'extend_video')
    for (const [item, rule] of [[en, cues.noDialogue.en], [cn, cues.noDialogue['zh-CN']]]) {
      if (newFootage) {
        assert.ok(item.text.endsWith(rule), label)
        assert.equal(item.text.split(rule).length, 2, label)
        if (item.shots) assert.ok(item.shots.sound.endsWith(rule), label)
        if (['voice_reference', 'speech_driven'].includes(workflow.operation)) {
          assert.doesNotMatch(item.text, /["“”]/, label)
        }
      } else {
        assert.ok(!item.text.includes(rule), label)
      }
    }
    if (workflow.kind === 'video') {
      // Keep the clip focused on one action, including the optional continuation hint.
      if (en.story === 'train') assert.doesNotMatch(en.text, /she sips|she drinks|lifts? (?:the|her) glass/i, label)
      assert.doesNotMatch([en.text, en.tip].join(' '), /\b(?:smil\w*|dimple\w*|laugh\w*|grins?|grinning|looks? up|tilts? her head)\b/i, label)
    }
    if (en.story === 'soda' && (workflow.mode === 't2i' || workflow.mode === 't2v')) {
      assert.match(en.text, /soda shop/i, label)
      assert.match(en.text, /counter/i, label)
      assert.match(en.text, /fair/i, label)
      assert.match(en.text, /influencer/i, label)
      assert.match(en.text, /film/i, label)
      assert.match(en.text, /front|faces |facing |square|straight toward/i, label)
      assert.doesNotMatch(en.text, /sideways|profile view|three.quarter|natural flush|rosy/i, label)
    }
    if (en.story === 'soda' && ['text_to_image', 'text_to_video', 'first_frame', 'reference_media'].includes(workflow.operation)) {
      assert.doesNotMatch(en.text, /wind chime|bubbles?|fizz/i, label)
      if (workflow.operation === 'text_to_image') {
        assert.match(en.text, /hand.*glass.*straw/i, label)
      } else {
        assert.match(en.text, /lift.*sip/i, label)
      }
    }
    if (en.story === 'train' && ['text_to_image', 'text_to_video'].includes(workflow.operation)) {
      assert.match(en.text, /inside (?:the )?(?:train|carriage|first car)/i, label)
      assert.match(en.text, /(?:looks?|looking|gazes?|gazing) out [^.]*\b(?:sea|water)\b/i, label)
      assert.doesNotMatch(en.text, /(?:at|facing) the camera|meet the lens|both eyes|turns? her head/i, label)
    }
    if (en.story === 'train' && ['text_to_video', 'first_frame', 'first_last_frame'].includes(workflow.operation)) {
      assert.match(en.text, /train/i, label)
      assert.match(en.text, /left/i, label)
      assert.match(en.text, /reflect/i, label)
      if (workflow.operation === 'text_to_video') {
        assert.match(en.text, /Miyazaki/i, label)
        if (en.level !== 'Starter') assert.match(en.text, /one window width/i, label)
      }
    }
    assert.doesNotMatch(en.text, /\p{Script=Han}/u)
    assert.ok(cn.text.length <= 220 && en.text.split(/\s+/).length <= 120, label)
    for (const example of [en, cn]) {
      assert.equal(themeForPrompt(example.text), en.theme, example.text)
      assert.equal(themeForPrompt(example.text + ' Add a little more contrast.'), en.theme, label)
      for (const mention of parseMentions(example.text)) {
        const n = Number(mention.label.slice(mention.kind.length + 1))
        assert.ok(n > 0 && n <= counts(mention.kind), label + ' ' + mention.label)
      }
    }
  }
  return [...english, ...chinese]
}

test('each image series has its own localized starting points and supported single and paired scenes', () => {
  const starts = new Set()
  for (const model of models.filter(m => m.kind === 'image')) {
    const profile = catalog.profiles[model.series_id]
    const scenes = model.mode === 't2i' ? ['text'] : catalog.groups[profile[model.mode]]
    for (const scene of scenes) {
      const name = catalog.scenes[scene].name
      assert.ok(zh[name] ?? metadata[name], name)
      const examples = localized(model, scene, scene === 'text' ? [] : ['image'])
      if (scene === 'text') {
        starts.add(examples[0].text)
        for (const example of examples) assert.ok(example.tip && !example.text.includes(example.tip))
      }
      if (model.input_slots.length > 1) {
        const pair = localized(model, scene, ['image', 'image'])
        if (['reference', 'style', 'outfit', 'replace'].includes(scene)) {
          for (const item of pair) {
            assert.match(item.text, /@image1/)
            assert.match(item.text, /@image2/)
          }
        }
      }
    }
  }
  const generators = models.filter(m => m.mode === 't2i')
  assert.equal(starts.size, new Set(generators.map(m => m.series_id)).size)
  const first = series => promptExamples(generators.find(m => m.series_id === series), 'text', [], 'en')[0]
  assert.match(first('qwen-image').text, /cherry soda/i)
  assert.match(first('minimax-h3-image').text, /cherry soda/i)
  assert.match(first('anima').text, /anime/i)
  assert.equal(themeForPrompt('An unrelated prompt'), undefined)
})

test('a still can continue into a matching edit and two-frame video in another language', () => {
  const editor = models.find(m => m.mode === 'i2i')
  const animator = models.find(m => m.operation === 'first_last_frame')
  const edits = promptExamples(editor, 'edit', ['image'], 'zh-CN')
  const clips = promptExamples(animator, '', ['image', 'image'], 'en')
  for (const model of models.filter(m => m.mode === 't2i')) {
    for (const start of promptExamples(model, 'text', [], 'en')) {
      const props = start.story === 'soda' ? [/cherry/i, /bow/i, /ivory/i] : [/train/i, /sea/i, /straw hat/i, /red ribbon/i, /reflect|mirror/i, /Miyazaki/i]
      for (const prop of props) assert.match(start.text, prop, model.id)
      if (start.story === 'soda') assert.match(start.text, /drop|bead|dew/i, model.id)
      const edit = edits.find(item => item.theme === themeForPrompt(start.text))
      assert.equal(edit.tip, themes.tips.animatePair['zh-CN'])
      const clip = clips.find(item => item.theme === themeForPrompt(edit.text))
      assert.equal(clip.story, start.story)
      assert.equal(clip.level, start.level)
      assert.match(clip.text, start.story === 'soda' ? /drop/i : /reflection/i)
    }
  }
})

test('video methods choose examples for their input roles, model capabilities and language', () => {
  for (const model of models.filter(m => m.kind === 'video')) {
    const required = model.input_slots.slice(0, model.min_inputs).map(slot => slot.kind)
    const kinds = model.operation === 'reference_media' ? ['image'] : required
    if (model.operation === 'upscale') {
      assert.deepEqual(promptExamples(model, '', kinds, 'en'), [])
      continue
    }
    const examples = localized(model, '', kinds)
    if (model.input_slots.some(s => s.role === 'edited_frame')) {
      assert.equal(examples[0].text, video[model.operation + '_frame'].soda.en, model.id)
    }
    for (const example of examples) {
      if (['wan2.2', 'hunyuan-video-1.5', 'bernini-r', 'cosmos-predict2'].includes(model.series_id)) {
        assert.doesNotMatch(example.text, /\b(audio|music|sound|soundtrack|chimes?|hear)\b/i, model.id)
      }
      if (model.parameters.includes('target')) {
        assert.ok(example.target)
        assert.doesNotMatch(example.text, /@image|@video/)
      }
      if (model.operation === 'change_outfit' && kinds.length === 1) assert.doesNotMatch(example.text, /@image/)
      if (model.operation === 'erase') assert.match(example.text, /@video1/)
      if (model.operation === 'first_last_frame') assert.match(example.text, /@image1.*@image2/)
    }
    if (model.input_slots.length > kinds.length && model.mode === 'v2v') {
      for (const sample of localized(model, '', ['video', 'image'])) {
        assert.match(sample.text, /@video1/)
        assert.match(sample.text, /@image1/)
      }
    }
    if (model.multishot) {
      for (const { theme, shots } of localized(model, '', kinds, true)) {
        assert.equal(shots.shots.length, 2)
        const first = shots.shots[0].text
        assert.equal(themeForPrompt(first), theme)
        assert.deepEqual(Array.from(parseMentions(first), m => m.label), model.operation === 'first_frame' ? ['@image1'] : [])
        assert.ok(shots.sound)
        assert.equal(themeForPrompt(shotPrompt(shots, text => text)), theme)
      }
    }
  }
})

test('mixed reference examples mention only connected kinds and do not trigger motion transfer', () => {
  const pair = models.filter(m => m.mode === 'r2v' && m.series_id === 'minimax-h3')
  const model = pair.find(m => m.operation === 'reference_media')
  const imageOnly = models.find(m => m.operation === 'reference_media' && m.series_id === 'bernini-r')
  assert.deepEqual(promptExamples(imageOnly, '', ['video'], 'en'), [])
  for (const kinds of [['video'], ['audio'], ['video', 'audio'], ['image', 'video'], ['video', 'image', 'audio', 'image']]) {
    for (const { text } of localized(model, '', kinds)) {
      const labels = Array.from(parseMentions(text), m => m.label)
      const counts = { image: 0, video: 0, audio: 0 }
      assert.deepEqual(labels.sort(), kinds.map(k => '@' + k + ++counts[k]).sort())
      assert.equal(automaticRecipe(model, pair, kinds, text).operation, model.operation, text)
    }
  }
})

test('voice, motion and repair prompts keep automatic recipe selection stable', () => {
  for (const group of [
    models.filter(m => m.operation === 'restore'),
    models.filter(m => ['speech_driven', 'voice_reference'].includes(m.operation)).map(m => ({ ...m, mode: 'r2v' })),
    models.filter(m => m.mode === 'r2v' && m.series_id === 'minimax-h3'),
  ]) {
    for (const model of group.filter(m => m.operation !== 'reference_media')) {
      const kinds = model.input_slots.map(s => s.kind)
      for (const { text } of localized(model, '', kinds)) {
        const next = automaticRecipe(model, group, kinds, text)
        assert.equal(next.operation, model.operation, text)
        assert.equal(next.repair_type, model.repair_type, text)
      }
    }
  }
})

test('result actions keep the actual file even with a remembered edited-frame workflow', () => {
  const saved = models.find(m => m.operation === 'replace_subject' && m.input_slots.some(s => s.role === 'edited_frame'))
  for (const [kind, actions] of Object.entries(resultActions)) {
    for (const { mode, operation, role } of actions) {
      const asset = { id: 'output1', kind }
      const draft = { operation, inputs: [{ role, asset_id: asset.id }] }
      const state = initialSelection(draft, { workflow_id: saved.id, operation: saved.operation })
      const { workflow } = selectWorkflow(models, { mode, ...state, intent: operation, materials: [asset], prompt: '' })
      assert.equal(workflow.operation, operation)
      const { inputs } = bindInputs(workflow, initialMedia(mode, draft.inputs), [asset], key => key, 'en')
      assert.deepEqual(inputs, draft.inputs, mode)
    }
  }
})

test('opening an output saves the previous method draft and respects manually restored prompts', () => {
  const state = { params: { image_scene: 'outfit' }, operation: 'edit_image', workflow_id: 'qwen' }
  const draft = { mode: 'i2i', operation: 'edit_image', inputs: [{ role: 'source_image', asset_id: 'a' }] }
  const edited = initialPrompts(draft, state, 'Change the dress', { edit: { prompt: 'Warm light' } })
  assert.equal(edited.prompt, 'Warm light')
  assert.equal(edited.methods.outfit.prompt, 'Change the dress')
  assert.equal(initialSelection(draft, state).settings.values.image_scene, 'edit')
  assert.equal(initialPrompts({ ...draft, prompt: 'My text' }, state, 'old', {}).prompt, 'My text')
  const video = { mode: 'v2v', operation: 'edit_video', inputs: [{ role: 'source_video', asset_id: 'v' }] }
  const next = initialPrompts(video, { operation: 'erase' }, 'Remove the hat', {})
  assert.equal(next.prompt, '')
  assert.equal(next.methods.erase.prompt, 'Remove the hat')
  assert.equal(initialPrompts(video, { operation: 'edit_video' }, 'My edit', {}).prompt, 'My edit')
})
