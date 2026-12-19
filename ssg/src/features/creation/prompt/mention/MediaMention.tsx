import { closeHistory } from '@tiptap/pm/history'
import { Node } from '@tiptap/core'
import { NodeViewWrapper, ReactNodeViewRenderer, type NodeViewProps } from '@tiptap/react'
import { Plugin, type EditorState } from '@tiptap/pm/state'
import { Suggestion } from '@tiptap/suggestion'
import { shift, size } from '@floating-ui/dom'
import { parseMentions } from '../../references/mentions'
import { MentionButton } from './MentionView'
import type { MenuKeys, MenuProps } from './MentionSuggestions'

function MediaMentionView({ node, editor, getPos }: NodeViewProps) {
  return <NodeViewWrapper as="span" className="mention-wrapper" contentEditable={false}>
    <MentionButton label={node.attrs.label} replace={label => {
      const from = getPos()
      if (from !== undefined) editor.chain().focus().insertContentAt({ from, to: from + node.nodeSize },
        { type: node.type.name, attrs: { label }, marks: node.toJSON().marks }).run()
    }} />
  </NodeViewWrapper>
}

type Options = {
  show: (props?: MenuProps) => void
  onKey: MenuKeys
  enabled: () => boolean
}

function convertMentions(state: EditorState, typing: boolean) {
  const replacements: { from: number; to: number; label: string }[] = []
  const { selection, doc } = state
  doc.descendants((node, pos) => {
    if (node.type.spec.code) return false
    if (!node.text?.includes('@') || node.marks.some(mark => mark.type.spec.code || mark.type.name === 'link')) return
    for (const { from, to, label } of parseMentions(node.text)) {
      // Leave the last digits editable until a delimiter, selection change or blur.
      if (typing && selection.empty && selection.from === pos + to) continue
      replacements.push({ from: pos + from, to: pos + to, label })
    }
  })
  if (!replacements.length) return
  const tr = state.tr
  for (const { from, to, label } of replacements.reverse()) {
    const marks = doc.resolve(from).nodeAfter?.marks
    tr.replaceWith(from, to, state.schema.nodes.mediaMention.create({ label }, null, marks))
  }
  return tr
}

export const MediaMention = Node.create<Options>({
  name: 'mediaMention',
  group: 'inline',
  inline: true,
  atom: true,
  selectable: false,
  priority: 1100,
  addAttributes: () => ({ label: { default: '', rendered: false } }),
  renderText: ({ node }) => node.attrs.label,
  renderHTML: ({ node }) => ['span', { 'data-media-mention': node.attrs.label }, node.attrs.label],
  // HTML pasted from another editor is scanned as text, never trusted as a file.
  addNodeView: () => ReactNodeViewRenderer(MediaMentionView, { as: 'span' }),
  addKeyboardShortcuts() {
    const remove = (backward: boolean) => {
      const { selection, tr } = this.editor.state
      const { $from, from } = selection
      if (!selection.empty || (backward ? $from.nodeBefore : $from.nodeAfter)?.type !== this.type) return false
      this.editor.view.dispatch(closeHistory(tr).delete(backward ? from - 1 : from, backward ? from : from + 1))
      return true
    }
    return { Backspace: () => remove(true), Delete: () => remove(false) }
  },
  addProseMirrorPlugins() {
    const { editor, options } = this
    let continuingNumber = false
    return [
      new Plugin({
        view(view) {
          let timer: ReturnType<typeof setTimeout>
          return {
            update(_, previous) {
              const { doc, selection } = view.state
              if (!editor.isFocused) continuingNumber = false
              if (doc === previous.doc && selection.eq(previous.selection)) return
              continuingNumber = false
              clearTimeout(timer)
              const text = selection.$from.nodeBefore?.text
              if (!selection.empty || !text || !text.includes('@') || !/\d$/.test(text)) return
              timer = setTimeout(() => {
                if (view.composing || !editor.isFocused) return
                view.dispatch(view.state.tr.setMeta('commitMentions', true).setMeta('addToHistory', false))
                continuingNumber = view.state.selection.$from.nodeBefore?.type.name === 'mediaMention'
              }, 450)
            },
            destroy: () => clearTimeout(timer),
          }
        },
        props: {
          handleTextInput(view, from, to, text) {
            // A pause between digits must not split a multi-digit reference.
            if (!continuingNumber || from !== to || !/^\d+$/.test(text)) return false
            const previous = view.state.doc.resolve(from).nodeBefore
            if (previous?.type.name !== 'mediaMention') return false
            const label = previous.attrs.label + text
            view.dispatch(view.state.tr.replaceWith(from - 1, from, previous.type.create({ label }, null, previous.marks)))
            continuingNumber = true
            return true
          },
          handleDOMEvents: {
            compositionend(view) {
              requestAnimationFrame(() => {
                if (!view.isDestroyed) view.dispatch(view.state.tr.setMeta('compositionFinished', true))
              })
            },
          },
        },
        appendTransaction(transactions, _, state) {
          if (editor.view.composing) return
          const commit = transactions.some(tr => tr.getMeta('blur') || tr.getMeta('paste') ||
            tr.getMeta('preventUpdate') || tr.getMeta('commitMentions') || tr.getMeta('uiEvent') === 'drop')
          if (!commit && !transactions.some(tr => tr.docChanged || tr.selectionSet || tr.getMeta('compositionFinished'))) return
          return convertMentions(state, !commit && editor.isFocused)
        },
      }),
      Suggestion<never, string>({
        editor,
        decorationClass: 'mention-query',
        floatingUi: {
          strategy: 'fixed',
          middleware: [shift({ padding: 8 }), size({ padding: 8, apply({ availableHeight, elements }) {
            elements.floating.style.setProperty('--menu-space', Math.max(60, availableHeight) + 'px')
          } })],
        },
        findSuggestionMatch({ $position }) {
          if (!options.enabled() || $position.parent.type.spec.code || $position.marks().some(mark => mark.type.spec.code || mark.type.name === 'link')) return null
          const before = $position.nodeBefore?.text ?? ''
          const match = /(?:^|[^a-z0-9_])@([\p{L}\p{N}_.-]*)$/iu.exec(before)
          if (!match || /(?:https?:\/\/|mailto:)\S*$/i.test(before)) return null
          const query = match[1]
          const to = $position.pos
          return { query, text: '@' + query, range: { from: to - query.length - 1, to } }
        },
        shouldShow: ({ transaction }) => !transaction.getMeta('blur') && !transaction.getMeta('preventUpdate') &&
          !transaction.getMeta('paste') && !editor.view.composing,
        command: ({ range, props: label }) => {
          editor.chain().focus().insertContentAt(range, { type: this.name, attrs: { label } }).run()
        },
        render: () => ({
          onUpdate: props => { if (!props.loading) options.show(props) },
          onExit: () => options.show(),
          onKeyDown: ({ event }) => options.onKey(event),
        }),
      }),
    ]
  },
})
