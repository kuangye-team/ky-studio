import assert from 'node:assert/strict'
import test from 'node:test'
import { getSchema, Node } from '@tiptap/core'
import { MarkdownManager } from '@tiptap/markdown'
import StarterKit from '@tiptap/starter-kit'
import { load } from './load.mjs'
import video from '../../shared/business/locales/examples/video.json' with { type: 'json' }

const { initialMedia } = await load('features/creation/inputBinding')
const { buildMediaReferences, jobReferences, missingMention, parseMentions, renumberMentions } =
  await load('features/creation/references/mentions')
const { promptMarkdown } = await load('features/creation/prompt/promptMarkdown')

const labels = text => Array.from(parseMentions(text), m => m.label)
const photos = ['a', 'b', 'c'].map(id => ({ id, kind: 'image' }))
const assets = new Map([...photos, { id: 'sound', kind: 'audio' }, { id: 'clip', kind: 'video' }].map(a => [a.id, a]))
const build = (mode, ids) => buildMediaReferences({ mode }, initialMedia(mode, [], ids), assets, false)

test('mentions allow adjacent tokens, localized text and multi-digit numbers', () => {
  assert.deepEqual(labels('@IMAGE12@audio1@video03!'), ['@image12', '@audio1', '@video3'])
  const example = video.motion_transfer.soda['zh-CN']
  assert.deepEqual(labels(example.replaceAll(' ', '')), ['@image1', '@video1'])
  for (const text of ['@name', 'me@image1.com', '@image12abc', 'https://site.test/@image1',
    'Video 16:9', 'Image 1', '@audio', '`@audio3`', '```\n@image1\n```']) {
    assert.deepEqual(labels(text), [], text)
  }
})

test('a missing original or first frame cannot steal a later image position', () => {
  const editing = initialMedia('i2i', [{ role: 'reference_image', asset_id: 'b' }])
  const slots = ['first', 'last'].map(role => ({ role, kind: 'image' }))
  const frames = initialMedia('i2v', [{ role: 'last', asset_id: 'b' }])
  for (const refs of [
    buildMediaReferences({ mode: 'i2i', kind: 'image' }, editing, assets, false),
    buildMediaReferences({ mode: 'i2v', input_slots: slots }, frames, assets, false),
  ]) {
    assert.equal(missingMention('@image1', refs), '@image1')
    assert.equal(missingMention('@image2', refs), undefined)
    assert.equal(refs.items[1].asset.id, 'b')
  }
})

test('moves and removals follow the remaining files across mixed kinds in one pass', () => {
  const refs = build('r2v', ['a', 'clip', 'b', 'sound', 'c'])
  assert.deepEqual(refs.items.map(r => r.label), ['@image1', '@video1', '@image2', '@audio1', '@image3'])
  const prompt = '@image1@image2 @video1 @image1 @audio1 @image3 `@image2`'
  assert.equal(renumberMentions(refs, ['b', 'clip', 'a', 'sound', 'c'])(prompt),
    '@image2@image1 @video1 @image2 @audio1 @image3 `@image2`')
  const next = ['clip', 'b', 'sound', 'c']
  const changed = renumberMentions(refs, next)(prompt)
  assert.equal(changed, '@image3@image1 @video1 @image3 @audio1 @image2 `@image2`')
  assert.equal(missingMention(changed, build('r2v', next)), '@image3')
  assert.equal(missingMention(changed, build('r2v', [...next, 'a'])), undefined)
})

test('deleted files in job history and reopened drafts keep their place', () => {
  const inputs = ['gone', 'b'].map(asset_id => ({ asset_id, role: 'reference_image' }))
  for (const refs of [jobReferences(inputs, photos, false),
    buildMediaReferences({ mode: 'r2v' }, initialMedia('r2v', inputs), assets, false)]) {
    assert.equal(missingMention('@image1 @image2', refs), '@image1')
    assert.equal(refs.items[1].asset.id, 'b')
  }
})

test('an atom-only prompt and formatting around references survive Markdown serialization', () => {
  const mention = Node.create({
    name: 'mediaMention', group: 'inline', inline: true, atom: true,
    addAttributes: () => ({ label: { default: '' } }),
  })
  const extensions = [StarterKit, mention]
  const schema = getSchema(extensions)
  const editor = { schema, markdown: new MarkdownManager({ extensions }) }
  const atom = schema.nodes.mediaMention.create({ label: '@image1' })
  const serialize = content => promptMarkdown(editor, schema.nodes.doc.create(null, schema.nodes.paragraph.create(null, content)))
  assert.equal(serialize([atom]), '@image1')
  assert.equal(serialize([atom, atom]), '@image1@image1')
  const bold = [schema.marks.bold.create()]
  assert.equal(serialize([schema.text('Use ', bold), atom.mark(bold)]), '**Use @image1**')
  assert.equal(serialize([schema.text('Use'), atom, schema.text('here')]), 'Use @image1 here')
})
