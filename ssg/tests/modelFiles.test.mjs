import assert from 'node:assert/strict'
import test from 'node:test'
import {
  automaticDownload, downloadSources, fileStatus, hfMirror, mirrorName, mirrorPreview, normalizeMirror,
  preferredFileChanges, preferredWorkflowId, requiredFileStatus, resolveModelFiles,
} from '../src/features/models/files.ts'
import { fileSetting } from '../src/features/models/loader.ts'

test('a custom mirror keeps its prefix and the original revision, nested path and query', () => {
  const suffix = '/BreezeBlue/Breeze-TTS-2/resolve/pinned/audio_tokenizer/a%20b.json?x=a%2Fb&download=1'
  const original = 'https://huggingface.co' + suffix + '#ignored'
  for (const prefix of ['https://hf-mirroe.dev.com/hg', 'https://mirror.example', 'http://localhost:8888/api/hf',
    'https://proxy.example/https://huggingface.co']) {
    assert.equal(mirrorPreview(prefix, original), prefix + suffix)
    assert.equal(mirrorPreview(' ' + prefix + '/// ', original), prefix + suffix)
  }
  for (const invalid of ['', 'host/hg', 'https:///hg', 'file:///tmp', 'https://name:pass@host',
    'https://host?key=value', 'https://host#section', 'https://host:0', 'https://host/a b']) {
    assert.equal(mirrorPreview(invalid, original), undefined, invalid)
  }
})

test('only configured mirrors are added to Hugging Face sources, including bundles', () => {
  const source = { label: 'Hugging Face', url: 'https://huggingface.co/a/b/resolve/v1/a%20b?download=true', size_bytes: 34 }
  const mirror = { ...source, label: 'HF Mirror', url: 'https://hf-mirror.com/a/b/resolve/v1/a%20b?download=true',
    mirrorBase: hfMirror.base, originalUrl: source.url }
  const other = { url: 'https://huggingface.co.example/a/b' }
  const catalog = Object.freeze([source, other])
  assert.deepEqual(downloadSources(catalog, []), [source, other])
  assert.deepEqual(downloadSources(catalog, [hfMirror]), [source, other, mirror])
  assert.deepEqual(downloadSources([mirror, source], [hfMirror]), [mirror, source])
  assert.deepEqual(downloadSources([other], [hfMirror]), [other])
  const base = normalizeMirror(' https://EXAMPLE.com/hg/// ')
  assert.equal(base, 'https://example.com/hg')
  assert.equal(mirrorName(base), 'example.com/hg')
  const bundle = { ...source, url: 'https://hf.co/a/b/tree/v1', files: { 'a b': source.url } }
  const result = downloadSources([bundle], [{ base, name: 'Home' }, hfMirror])
  assert.deepEqual(result.map(s => s.label), ['Hugging Face', 'Home', 'HF Mirror'])
  assert.equal(result[1].url, 'https://example.com/hg/a/b/tree/v1')
  assert.equal(result[1].originalUrl, bundle.url)
  assert.deepEqual(result[1].files, bundle.files)
})

test('automatic downloads send only distinct applicable mirror bases and require a catalog source', () => {
  const mirrors = [hfMirror, { name: 'Home', base: 'https://mirror.example/hg' }]
  const options = sources => automaticDownload(downloadSources(sources, mirrors))
  assert.equal(options([]), undefined)
  assert.deepEqual(options([{ url: 'https://modelscope.cn/models/Org/Model/resolve/main/model.bin' }]),
    { automatic: true, mirror_bases: [] })
  assert.deepEqual(options(['Org', 'Team'].map(owner => ({
    url: 'https://huggingface.co/' + owner + '/Model/resolve/main/model.bin',
  }))), { automatic: true, mirror_bases: mirrors.map(m => m.base) })
})

const estimatedVram = (...args) => resolveModelFiles(...args).vram
const gib = 2 ** 30
const weight = (id, gb) => ({
  id, directory: 'diffusion_models', automatic_path: id, path: id,
  sizes: { [id]: gb * gib },
})

test('best match selects the highest complete set and keeps the current model on ties', () => {
  const stage = (id, bit, exists = true) => ({
    ...weight(id, 1), bit, exists, options: exists ? [id] : [], recommendations: [id],
  })
  const current = { id: 'current', weight_ids: ['a', 'b'] }
  const workflow = {
    ...current, files: [stage('a', 4), stage('b', 4)],
    weight_choices: [
      { id: 'tie', weight_ids: ['c', 'd'] }, current,
      { id: 'full', weight_ids: ['e', 'f'] },
      { id: 'gguf', additional_weight: true, weight_ids: ['g', 'h'] },
    ],
    weight_files: {
      c: stage('c', 4), d: stage('d', 4), e: stage('e', 16), f: stage('f', 16, false),
      g: stage('g', 6), h: stage('h', 6, null),
    },
  }
  assert.equal(preferredWorkflowId(workflow), 'current')
  workflow.weight_files.h = stage('h', 6)
  assert.equal(preferredWorkflowId(workflow), 'gguf')
  workflow.weight_files.f = stage('f', 16)
  assert.equal(preferredWorkflowId(workflow), 'full')
})

test('best match uses installed component bits, respects companions and leaves optional models alone', () => {
  const projector = { id: 'projector', companion_of: 'encoder', exists: false }
  const encoder = {
    ...weight('encoder', 1), directory: 'text_encoders', exists: true,
    recommendations: ['encoder', 'models/high', 'missing', 'medium'],
    bits: { encoder: 4, 'models/high': 16, missing: 32, medium: 8 },
    options: ['encoder', 'models/high', 'medium', 'unrelated'],
    companions: { 'models/high': projector },
  }
  const workflow = { files: [encoder, projector], optional_models: [{ ...encoder, id: 'style' }] }
  const pick = edits => preferredFileChanges(workflow, edits)
  assert.deepEqual(pick({}), { changes: [{ file: encoder, path: 'medium' }], unmatched: 0 })
  assert.deepEqual(pick({ encoder: 'medium' }).changes, [])
  projector.exists = true
  const [next] = pick({ encoder: 'medium' }).changes
  assert.equal(fileSetting(next.file, next.path), './models/high')
  assert.deepEqual(pick({ encoder: './models/high' }).changes, [])
  encoder.exists = null
  assert.deepEqual(pick({}), { changes: [], unmatched: 1 })
})

test('best match can clear a missing override without replacing a working subfolder', () => {
  const file = { ...weight('main', 8), exists: true, options: ['main', 'sub/main'] }
  const workflow = { files: [file] }
  assert.deepEqual(preferredFileChanges(workflow, { main: 'sub/main' }).changes, [])
  const [next] = preferredFileChanges(workflow, { main: 'old/main' }).changes
  assert.equal(fileSetting(next.file, next.path), '')
})

test('after matching, missing files and their companions offer completion until found', () => {
  const projector = { ...weight('projector', 1), exists: false, companion_of: 'encoder' }
  const encoder = { ...weight('encoder', 2), exists: true, companions: { encoder: projector } }
  const { required } = resolveModelFiles({ files: [encoder], optional_models: [] }, undefined, {})
  const states = matched => required.map(file => requiredFileStatus(file, file.path, matched).offerCompletion)
  assert.deepEqual(states(false), [false, false])
  assert.deepEqual(states(true), [false, true])
  assert.equal(requiredFileStatus(projector, projector.path, true, { exists: true }).offerCompletion, false)
  assert.equal(requiredFileStatus(encoder, encoder.path, false, { exists: false }).offerCompletion, true)
  assert.deepEqual(requiredFileStatus(encoder, encoder.path, true, { exists: null }),
    { status: 'unknown', offerCompletion: true })
})

test('uses the selected path and optional files without changing workflows', () => {
  const workflow = {
    vram_headroom_gib: 2, weight_ids: ['main'], files: [weight('main', 6)],
    optional_models: [{ id: 'style', directory: 'loras', path: '', sizes: { soft: gib / 4 } }],
  }
  const installed = {
    ...workflow,
    files: [{ ...weight('main', 6), sizes: { main: 5 * gib, 'models/main': 4 * gib } }],
  }
  assert.deepEqual(estimatedVram(workflow, undefined, {}), { minimum: 3.5, conservative: 8 })
  assert.deepEqual(estimatedVram(workflow, installed, {}), { minimum: 3.3, conservative: 7 })
  assert.deepEqual(estimatedVram(workflow, installed, { main: './models/main', style: 'soft' }), { minimum: 3.3, conservative: 6.3 })
  assert.deepEqual(estimatedVram(workflow, installed, { main: '', style: '' }), { minimum: 3.3, conservative: 7 })
  assert.equal(estimatedVram(workflow, installed, { style: 'unknown' }), undefined)
})

test('counts only the larger sequential weight and skips duplicate files', () => {
  const workflow = {
    vram_headroom_gib: 4, weight_ids: ['high', 'low'],
    files: [weight('high', 8), weight('low', 7)], optional_models: [],
  }
  const installed = {
    ...workflow, files: [weight('high', 8), weight('low', 9)],
    optional_models: [{ ...weight('low', 9), id: 'extra' }],
  }
  assert.deepEqual(estimatedVram(workflow, installed, {}), { minimum: 6.3, conservative: 13 })
})

test('uses the selected voice package instead of the workflow default', () => {
  const workflow = {
    files: [], optional_models: [], estimated_vram_gb: 7,
    voice_model: { options: [{ value: 'small', estimated_vram_gb: 4 }] },
  }
  assert.deepEqual(estimatedVram(workflow, undefined, {}, 'small'), { minimum: undefined, conservative: 4 })
})

test('switching an encoder adds its colocated projector only for GGUF', () => {
  const encoder = { ...weight('encoder', 8), directory: 'text_encoders', sizes: { encoder: 8 * gib, quant: 3 * gib } }
  const projector = { ...weight('projector', 1), directory: 'text_encoders', companion_of: encoder.id }
  encoder.companions = { quant: projector }
  const workflow = {
    vram_headroom_gib: 2, weight_ids: ['main'], files: [weight('main', 4), encoder], optional_models: [],
  }
  assert.deepEqual(estimatedVram(workflow, undefined, {}), { minimum: 4, conservative: 14 })
  assert.deepEqual(estimatedVram(workflow, undefined, { encoder: 'quant' }), { minimum: 3.8, conservative: 10 })
})

test('optional models and memory match the API for the same selection', async () => {
  const { default: cases } = await import('../../shared/tests/model-resolution.json', { with: { type: 'json' } })
  for (const file of cases.optional) {
    assert.equal(fileStatus(file, file.path), file.status)
  }
  for (const workflow of cases.memory) {
    assert.deepEqual(estimatedVram(workflow, undefined, {}) ?? null, workflow.expected)
  }
})

test('edits and explicit checks take precedence over the last inventory', () => {
  const file = { path: '', options: ['ready.pt'], recommendations: ['style.pt'], selected_recommendation: false, exists: false }
  assert.equal(fileStatus(file, 'style.pt'), 'missing')
  assert.equal(fileStatus(file, 'ready.pt'), 'available')
  assert.equal(fileStatus(file, 'ready.pt', { exists: null }), 'unknown')
  assert.equal(fileStatus({ ...file, exists: null }, 'style.pt'), 'unknown')
  assert.equal(fileStatus(file, 'style.pt', { exists: true }), 'available')
  assert.equal(fileStatus(file, '', { exists: true }), 'disabled')
  assert.equal(fileStatus(file, 'alias.pt', { exists: false, file: { selected_recommendation: true } }), 'missing')
})
