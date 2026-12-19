import { useTranslation } from '../../../shared/i18n'
import { Extension } from '@tiptap/core'
import { Markdown } from '@tiptap/markdown'
import { Slice } from '@tiptap/pm/model'
import { Plugin } from '@tiptap/pm/state'
import { EditorContent, useEditor } from '@tiptap/react'
import StarterKit from '@tiptap/starter-kit'
import { AtSign, Bold, Heading2, Italic, List, ListOrdered, Redo2, Type, Undo2 } from 'lucide-react'
import { promptMarkdown, PromptTokenizer } from './promptMarkdown'
import { MediaMention } from './mention/MediaMention'
import { MentionProvider } from './mention/MentionView'
import { MentionSuggestions, type MenuKeys, type MenuProps } from './mention/MentionSuggestions'
import type { References } from '../references/mentions'
import { useEffect, useId, useMemo, useRef, useState } from 'react'
import PromptDocuments, { type PromptLibrary } from './PromptDocuments'
import ExamplePicker, { type ExampleSelection } from './ExamplePicker'
import './prompt-editor.css'

const PromptInput = Extension.create<{ maxLength?: number; onLimit: () => void }>({
  name: 'promptInput',
  addProseMirrorPlugins() {
    const { editor, options } = this
    return [new Plugin({
      props: {
        handlePaste(view, event) {
          const clipboard = event.clipboardData
          if (!clipboard || clipboard.types.includes('text/html') || view.state.selection.$from.parent.type.spec.code) return false
          const text = clipboard.getData('text/plain')
          if (!text.trim() || !editor.markdown) return false
          const doc = view.state.schema.nodeFromJSON(editor.markdown.parse(text))
          const only = doc.childCount === 1 ? doc.firstChild : null
          const content = only?.type.name === 'paragraph' ? only.content : doc.content
          view.dispatch(view.state.tr.replaceSelection(new Slice(content, 0, 0)).setMeta('paste', true).scrollIntoView())
          return true
        },
      },
      filterTransaction(tr, state) {
        if (!options.maxLength || !tr.docChanged || !editor.markdown || tr.getMeta('preventUpdate')) return true
        const markdown = promptMarkdown(editor, tr.doc)
        if (markdown.length <= options.maxLength) return true
        // Allow an overlong imported draft to be shortened in several edits.
        if (markdown.length < promptMarkdown(editor, state.doc).length) return true
        options.onLimit()
        return false
      },
    })]
  },
})

type Props = {
  label: string
  value: string
  onChange: (markdown: string) => void
  placeholder: string
  disabled: boolean
  library: PromptLibrary
  references: References
  canMention: boolean
  compact?: boolean
  ideas?: ExampleSelection
  help?: string
}

export default function PromptEditor({ label, value, onChange, placeholder, disabled, library, references, canMention, compact, ideas, help }: Props) {
  const { maxLength } = library
  const { t } = useTranslation()
  const labelId = useId()
  const lastValue = useRef(value)
  const [menu, showMenu] = useState<MenuProps>()
  const keys = useRef<MenuKeys>(null)
  const enabled = useRef(canMention)
  enabled.current = canMention
  const [atLimit, setAtLimit] = useState(false)
  const [showFormat, setShowFormat] = useState(false)
  const extensions = useMemo(() => [
    StarterKit.configure({ link: { openOnClick: false, autolink: false, linkOnPaste: false }, trailingNode: false, underline: false }),
    Markdown.configure({ markedOptions: { breaks: true, tokenizer: new PromptTokenizer() } }),
    MediaMention.configure({
      enabled: () => enabled.current,
      show: showMenu,
      onKey: event => keys.current?.(event) ?? false,
    }),
    PromptInput.configure({ maxLength, onLimit: () => setAtLimit(true) }),
  ], [maxLength])

  const editor = useEditor({
    extensions,
    content: value,
    contentType: 'markdown',
    editable: !disabled,
    shouldRerenderOnTransaction: true,
    editorProps: {
      attributes: {
        class: 'prompt-document',
        role: 'textbox',
        'aria-multiline': 'true',
        'aria-labelledby': labelId,
        ...(help ? { 'aria-describedby': labelId + '-help' } : {}),
        'aria-placeholder': placeholder,
        'aria-readonly': String(disabled),
      },
    },
    onCreate({ editor }) {
      editor.view.dispatch(editor.state.tr.setMeta('commitMentions', true).setMeta('preventUpdate', true).setMeta('addToHistory', false))
    },
    onUpdate({ editor }) {
      const markdown = promptMarkdown(editor, editor.state.doc)
      lastValue.current = markdown
      setAtLimit(false)
      onChange(markdown)
    },
  })

  useEffect(() => {
    editor?.setEditable(!disabled, false)
  }, [editor, disabled])

  useEffect(() => {
    // Keep the current selection, undo stack and IME composition on local edits.
    if (!editor || value === lastValue.current) return
    editor.chain().setContent(value, { contentType: 'markdown', emitUpdate: false }).setMeta('addToHistory', false).run()
    lastValue.current = value
    setAtLimit(false)
  }, [editor, value])

  const controls = editor && [
    { label: t('Subtitle'), icon: Heading2, active: editor.isActive('heading', { level: 2 }), run: () => editor.chain().focus().toggleHeading({ level: 2 }).run() },
    { label: t('Bold'), icon: Bold, active: editor.isActive('bold'), run: () => editor.chain().focus().toggleBold().run() },
    { label: t('Italic'), icon: Italic, active: editor.isActive('italic'), run: () => editor.chain().focus().toggleItalic().run() },
    { label: t('Item List'), icon: List, active: editor.isActive('bulletList'), run: () => editor.chain().focus().toggleBulletList().run() },
    { label: t('Numbered List'), icon: ListOrdered, active: editor.isActive('orderedList'), run: () => editor.chain().focus().toggleOrderedList().run() },
    { label: t('Undo'), icon: Undo2, disabled: !editor.can().undo(), run: () => editor.chain().focus().undo().run() },
    { label: t('Redo'), icon: Redo2, disabled: !editor.can().redo(), run: () => editor.chain().focus().redo().run() },
  ]

  return (
    <div className="field prompt-field" data-compact={compact}>
      {ideas && <ExamplePicker {...ideas} disabled={disabled || !editor} apply={example => {
        if (editor?.chain().setContent(example.text, { contentType: 'markdown' }).setMeta('commitMentions', true).focus('end').run()) {
          ideas.apply(example)
        }
      }} />}
      <div className="field-line prompt-heading">
        <span className="field-label" id={labelId}>{label}</span>
        <div className="prompt-tools">
          {canMention && <button className="prompt-library-button" type="button" title={t('Insert media')}
            aria-label={t('Insert media')} disabled={disabled || !editor} onMouseDown={e => e.preventDefault()}
            onClick={() => {
              if (!editor) return
              const text = editor.state.selection.$from.nodeBefore?.text ?? ''
              editor.chain().focus().insertContent(/[a-z0-9_]$/i.test(text) ? ' @' : '@').run()
            }}>
            <AtSign size={16} /><span>{t('Insert media')}</span>
          </button>}
          {!compact && <PromptDocuments {...library} value={value} onChange={onChange} format="md" />}
          {!compact && <button type="button" className="prompt-format-switch" aria-expanded={showFormat}
            aria-controls={labelId + '-format'} onClick={() => setShowFormat(!showFormat)}>
            <Type size={14} />{t('Text Format')}
          </button>}
        </div>
      </div>
      <div className="prompt-editor">
        {!compact && <div id={labelId + '-format'} className="prompt-toolbar" data-open={showFormat} role="group" aria-label={label + t('Format')}>
          {controls?.map(({ label, icon: Icon, active, disabled: unavailable, run }) => (
            <button
              key={label}
              type="button"
              aria-label={label}
              title={label}
              aria-pressed={active}
              disabled={disabled || unavailable}
              onMouseDown={(event) => event.preventDefault()}
              onClick={run}
            >
              <Icon size={16} />
            </button>
          ))}
        </div>}
        <MentionProvider references={references}><EditorContent editor={editor} /></MentionProvider>
        {menu && canMention && <MentionSuggestions key={menu.query} menu={menu} references={references} keys={keys} />}
      </div>
      {help && <small className="field-help" id={labelId + '-help'}>{help}</small>}
      {atLimit && <small className="field-help" role="status">{t('Prompt can contain up to')} {maxLength} {t('characters.')}</small>}
    </div>
  )
}
