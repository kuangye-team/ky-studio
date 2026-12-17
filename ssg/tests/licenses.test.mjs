import test from 'node:test'
import assert from 'node:assert/strict'
import { readdirSync, readFileSync } from 'node:fs'
import catalog from '../../shared/licenses.json' with { type: 'json' }
import zh from '../src/locales/licenses.zh-CN.json' with { type: 'json' }
import { reviewKeys, selectionLicense, fileLicense } from '../src/features/licenses/terms.ts'
import { resolveModelFiles } from '../src/features/models/files.ts'

test('all catalog components and localized license summaries have reviewed terms', () => {
  const dir = new URL('../../shared/models/', import.meta.url)
  const ids = readdirSync(dir).filter(f => f.endsWith('.json')).flatMap(f =>
    JSON.parse(readFileSync(new URL(f, dir), 'utf8')).models.map(m => m.id))
  assert.deepEqual(Object.keys(catalog.components).sort(), ids.sort())
  for (const policy of Object.values(catalog.policies)) {
    for (const field of ['summary', 'model', 'output', 'hosting', ...(policy.disclosure ? ['disclosure'] : [])]) {
      assert.ok(zh[policy[field]], policy.name + ' ' + field)
    }
  }
})

const base = { id: 'model', path: 'model.pt', license_names: { 'model.pt': ['apache-2.0'] } }
const extra = {
  id: 'style', path: '', options: ['other/custom.pt', 'second.pt'], exists: false,
  selected_recommendation: false, recommendations: ['style.pt'], license_names: { 'style.pt': ['krea-detail'] },
}
const workflow = { model_name: 'Example', files: [base], optional_models: [extra] }
function inspect(w, edits) {
  return selectionLicense(w, resolveModelFiles(w, undefined, edits))
}

test('disabled and skipped styles do not count, selected files do', () => {
  for (const style of ['', 'skipped.pt']) {
    const license = inspect(workflow, { style })
    assert.equal(license.status, 'allowed')
    assert.deepEqual(reviewKeys(license), [])
  }
  const style = inspect(workflow, { style: 'style.pt' })
  assert.equal(style.policies[0].id, 'krea-detail')
  const custom = inspect(workflow, { style: 'other/custom.pt' })
  assert.equal(custom.status, 'unknown')
  assert.notDeepEqual(reviewKeys(custom), reviewKeys(inspect(workflow, { style: 'second.pt' })))
  assert.equal(fileLicense(extra, 'other/custom.pt', workflow).status, 'unknown')
})

test('switching to the Music3 Q4 encoder adds a separate review and keeps the model terms', () => {
  const id = 'text_encoders:minimax-music-3-text-encoder-pruned'
  const name = 'minimax_music3_text_encoder_pruned_Q4_0.gguf'
  const path = 'minimax_music3_text_encoder_pruned_int8_convrot.safetensors'
  const terms = catalog.components[id]
  const encoder = {
    id, path, license_names: {
      [path]: terms,
      [name]: [...terms, ...catalog.files[id + ':q4_0']],
    },
  }
  const music = { model_name: 'MiniMax Music 3', files: [encoder], optional_models: [] }
  const original = inspect(music, {})
  assert.equal(original.status, 'conditional')
  const selected = inspect(music, { [id]: 'encoders/' + name })
  assert.equal(selected.status, 'unknown')
  assert.deepEqual(selected.policies.map(p => p.id), ['unknown', 'minimax-music-3'])
  assert.deepEqual(reviewKeys(selected), [
    'unknown@' + catalog.policies.unknown.version + ':' + name,
    ...reviewKeys(original),
  ])
  assert.deepEqual(fileLicense(encoder, name, music), selected)
})

test('voice file and workflow licenses show the selected package and size', () => {
  const small = { value: 'small', model_parameters: '0.6B', directory: 'voices/Small', policy_ids: ['apache-2.0'] }
  const model = {
    ...workflow, model_parameters: '1.7B', files: [], optional_models: [],
    voice_model: { value: 'full', options: [small] },
  }
  const selection = selectionLicense(model, resolveModelFiles(model, undefined, {}, 'small'), 'small')
  assert.equal(selection.model_parameters, '0.6B')
  assert.equal(selection.components[0].name, 'Small')
  assert.equal(selection.status, 'allowed')
  assert.deepEqual(fileLicense({ voice_version: 'small' }, small.directory, model), selection)
})

test('version changes and same-name uploads trigger review while keeping the base terms', () => {
  const file = { ...base, license_names: { 'model.pt': ['flux-2-klein-9b'] } }
  const first = fileLicense(file, 'mirror/model.pt', workflow)
  assert.deepEqual(reviewKeys(first), reviewKeys(fileLicense(file, 'model.pt', workflow)))
  const changed = structuredClone(first)
  changed.policies[0].version += '-changed'
  assert.notDeepEqual(reviewKeys(first), reviewKeys(changed))
  const upload = fileLicense({ ...file, unverified_paths: ['mirror/model.pt'] }, 'mirror/model.pt', workflow)
  assert.equal(upload.status, 'restricted')
  assert.deepEqual(upload.policies.map(p => p.id), ['flux-2-klein-9b', 'unknown'])
  assert.equal(reviewKeys(upload).length, 2)
})
