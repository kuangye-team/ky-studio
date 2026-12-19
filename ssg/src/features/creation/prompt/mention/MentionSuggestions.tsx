import type { SuggestionProps } from '@tiptap/suggestion'
import { useId, useImperativeHandle, useLayoutEffect, useRef, useState, type Ref } from 'react'
import { createPortal } from 'react-dom'
import { useTranslation } from '../../../../shared/i18n'
import { Thumb } from '../../../assets/Preview'
import type { References } from '../../references/mentions'

export type MenuKeys = (event: KeyboardEvent) => boolean
export type MenuProps = SuggestionProps<never, string>

export function MentionSuggestions({ menu, references, keys }: {
  menu: MenuProps; references: References; keys: Ref<MenuKeys>
}) {
  const { t } = useTranslation()
  const listId = useId()
  const element = useRef<HTMLDivElement>(null)
  const [selected, setSelected] = useState(0)
  const query = menu.query.toLowerCase()
  const options = references.items.flatMap(({ asset, label }) => asset &&
    (label.slice(1).startsWith(query) || asset.name.toLowerCase().includes(query)) ? [{ asset, label }] : [])
  const current = Math.min(selected, options.length - 1)
  useLayoutEffect(() => menu.mount(element.current!), [menu.mount])
  useLayoutEffect(() => {
    const textbox = menu.editor.view.dom
    textbox.setAttribute('aria-controls', listId)
    if (current >= 0) textbox.setAttribute('aria-activedescendant', listId + '-' + current)
    element.current?.querySelector('[aria-selected=true]')?.scrollIntoView({ block: 'nearest' })
    return () => {
      textbox.removeAttribute('aria-controls')
      textbox.removeAttribute('aria-activedescendant')
    }
  }, [current, listId, menu.editor])

  useImperativeHandle(keys, () => event => {
    if (event.isComposing || !options.length) return false
    if (event.key === 'Enter') {
      menu.command(options[current].label)
      return true
    }
    if (event.key !== 'ArrowUp' && event.key !== 'ArrowDown') return false
    setSelected((current + (event.key === 'ArrowUp' ? -1 : 1) + options.length) % options.length)
    return true
  })
  return createPortal(
    <div ref={element} id={listId} className="mention-suggestions" role="listbox" aria-label={t('Insert media')}
      onMouseDown={event => event.preventDefault()}>
      {options.length ? options.map(({ label, asset }, i) => (
        <button type="button" role="option" tabIndex={-1} aria-selected={current === i} className="mention-option"
          key={label} id={listId + '-' + i} onClick={() => menu.command(label)} onMouseMove={() => setSelected(i)}>
          <span className="mention-thumb" aria-hidden="true"><Thumb asset={asset} /></span>
          <strong>{label}</strong><span>{asset.name}</span>
        </button>
      )) : <p role="status">{t(references.loading ? 'Loading media…'
        : references.items.some(item => item.asset) ? 'No matches' : 'Add media to see it here.')}</p>}
    </div>, document.body)
}
