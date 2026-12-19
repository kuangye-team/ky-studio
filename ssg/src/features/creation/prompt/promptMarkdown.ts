import type { Editor } from '@tiptap/core'
import { Fragment, type Node as EditorNode } from '@tiptap/pm/model'
import { Tokenizer } from 'marked'

export class PromptTokenizer extends Tokenizer {
  html(source: string) {
    if (/^ {0,3}<\/?d>/i.test(source)) return
    return super.html(source)
  }

  tag(source: string) {
    if (/^<\/?d>/i.test(source)) return
    return super.tag(source)
  }
}

// Restore text before serialization so marks spanning mentions are preserved.
// A document made solely of atom nodes otherwise has empty textContent.
function asText(node: EditorNode): EditorNode {
  if (node.type.name === 'mediaMention') return node.type.schema.text(node.attrs.label, node.marks)
  if (node.isLeaf) return node
  const children: EditorNode[] = []
  node.forEach(child => {
    const previous = children.at(-1)
    if ((child.type.name === 'mediaMention' && /[a-z0-9_]$/i.test(previous?.text ?? '')) ||
      (previous?.type.name === 'mediaMention' && /^[a-z0-9_]/i.test(child.text ?? ''))) {
      children.push(node.type.schema.text(' '))
    }
    children.push(child)
  })
  return node.copy(Fragment.fromArray(children.map(asText)))
}

export function promptMarkdown(editor: Editor, document: EditorNode) {
  const doc = asText(document)
  if (!doc.textContent.trim()) return ''
  const markdown = editor.markdown!.serialize(doc.toJSON())
  // Keep model tokens readable only when the formatted document still round-trips.
  const literal = markdown.replace(/\\([\\`*_[\]~])/g, '$1')
    .replaceAll('&lt;', '<').replaceAll('&gt;', '>').replaceAll('&amp;', '&')
  if (literal !== markdown && doc.eq(editor.schema.nodeFromJSON(editor.markdown!.parse(literal)))) return literal
  return markdown
}
