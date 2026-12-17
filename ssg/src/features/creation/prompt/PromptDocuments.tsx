import { useAssets, useUploadAsset } from '../../assets/queries'
import { Check, FileText, FolderOpen, Plus, Replace, Save, Search, X } from 'lucide-react'
import { useState, type FormEvent } from 'react'
import { formatSize } from '../../../shared/utils/format'
import { message } from '../../../shared/api/client'
import { AssetStatus } from '../../assets/AssetSearch'
import { Pager } from '../../../shared/ui/Pager'
import { useDocument } from '../../assets/DocumentPreview'
import { localizeMessage, useTranslation } from '../../../shared/i18n'
import { DialogAction, Modal } from '../../../shared/ui'
import './prompt-documents.css'

export type PromptLibrary = {
  notify: (message: string) => void
  maxLength: number
}

type Props = PromptLibrary & {
  value: string
  onChange: (text: string) => void
  format: 'txt' | 'md'
}

export default function PromptDocuments(props: Props) {
  const { t } = useTranslation()
  const [dialog, setDialog] = useState<'open' | 'save'>()
  const close = () => setDialog(undefined)
  return <>
    <button type="button" className="prompt-library-button" title={t('Choose from Media Library')}
      aria-label={t('Choose from Media Library')} onClick={() => setDialog('open')}>
      <FolderOpen size={16} /><span>{t('Media Library')}</span>
    </button>
    <button type="button" className="prompt-library-button" title={t('Save to Media Library')}
      aria-label={t('Save to Media Library')} disabled={!props.value.trim()} onClick={() => setDialog('save')}>
      <Save size={15} /><span>{t('Save')}</span>
    </button>
    {dialog === 'open' && <ChooseDocument {...props} close={close} />}
    {dialog === 'save' && <SaveDocument {...props} close={close} />}
  </>
}

function ChooseDocument({ value, onChange, maxLength, close }: Props & { close: () => void }) {
  const { t } = useTranslation()
  const [query, setQuery] = useState('')
  const [id, setId] = useState('')
  const [offset, setOffset] = useState(0)
  const limit = 12
  const documents = useAssets({ kind: 'document', q: query, offset, limit })
  const matches = documents.data?.items ?? []
  const selected = matches.find(asset => asset.id === id)
  const result = useDocument(selected)
  const text = result?.content?.text ?? ''
  const hasPrompt = !!value.trim()
  const combined = hasPrompt ? value.trimEnd() + '\n\n' + text : text
  const error = !result ? '' : !result.content ? t('This file cannot be previewed.')
    : !text.trim() ? t('This document has no text.')
    : text.length > maxLength ? t('Use up to {{limit}} characters.', { limit: maxLength }) : ''

  function apply(content: string) {
    onChange(content)
    close()
  }

  return <Modal title={t('Choose from Media Library')} close={close}>
    <div className="modal-body prompt-picker">
      <div className="search-field">
        <Search size={15} />
        <input type="search" aria-label={t('Search documents')} placeholder={t('Search documents')}
          value={query} onChange={e => { setQuery(e.target.value); setOffset(0); setId('') }} />
      </div>
      <div className="prompt-list">
        {matches.map(asset => <button type="button" key={asset.id} aria-pressed={id === asset.id}
          onClick={() => setId(asset.id)}>
          <FileText size={17} /><span>{asset.name}</span><small>{formatSize(asset.size)}</small>
        </button>)}
        <AssetStatus query={documents} />
        {documents.data && !matches.length && <p className="field-help">{t(query.trim() ? 'No matches' : 'Upload a TXT, MD, or DOCX file in the Media Library, or save a prompt here.')}</p>}
      </div>
      {documents.data && <Pager offset={offset} total={documents.data.total} limit={limit} onChange={value => { setOffset(value); setId('') }} />}
      {selected && (!result ? <p role="status">{t('Opening document…')}</p>
        : error ? <p className="inline-message bad" role="alert">{error}</p>
        : <pre className="prompt-excerpt">{text}</pre>)}
      {!!text && !error && combined.length > maxLength &&
        <small className="field-help" role="status">{t('Appending this text would exceed {{limit}} characters.', { limit: maxLength })}</small>}
      <div className="actions end wrap">
        <DialogAction icon={X} className="secondary" onClick={close}>{t('Cancel')}</DialogAction>
        {hasPrompt && <DialogAction icon={Replace} className="secondary" disabled={!text || !!error}
          onClick={() => apply(text)}>{t('Replace prompt')}</DialogAction>}
        <DialogAction icon={hasPrompt ? Plus : Check} className="primary" disabled={!text || !!error || combined.length > maxLength}
          onClick={() => apply(combined)}>{t(hasPrompt ? 'Append to prompt' : 'Use this text')}</DialogAction>
      </div>
    </div>
  </Modal>
}

function SaveDocument({ value, format, notify, close }: Props & { close: () => void }) {
  const upload = useUploadAsset()
  const { t } = useTranslation()
  const [name, setName] = useState(() => Array.from(value.trim().split('\n')[0].replace(/[\\/:*?"<>|#]/g, '').trim()).slice(0, 40).join(''))
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const base = name.trim().replace(/\.(md|txt|docx)$/i, '').trim()
  async function save(event: FormEvent) {
    event.preventDefault()
    if (!base || busy) return
    setBusy(true)
    try {
      const file = new File([value], base + '.' + format, { type: format === 'md' ? 'text/markdown' : 'text/plain' })
      await upload(file)
      notify('Saved to the Media Library.')
      close()
    } catch (e) {
      setError(message(e))
      setBusy(false)
    }
  }

  return <Modal title={t('Save to Media Library')} close={() => { if (!busy) close() }}>
    <form className="modal-body" onSubmit={save}>
      <label className="field">
        <span className="field-label">{t('Document name')}</span>
        <div className="prompt-filename">
          <input maxLength={180} required value={name} disabled={busy} onFocus={e => e.target.select()}
            onChange={e => setName(e.target.value.replace(/[\\/:*?"<>|]/g, ''))} />
          <small>.{format}</small>
        </div>
      </label>
      <pre className="prompt-excerpt">{value}</pre>
      {error && <p className="inline-message bad" role="alert">{localizeMessage(error, t)}</p>}
      <div className="actions end">
        <DialogAction icon={X} className="secondary" onClick={close} disabled={busy}>{t('Cancel')}</DialogAction>
        <DialogAction icon={Save} type="submit" className="primary" busy={busy} disabled={!base}>{t(busy ? 'Saving...' : 'Save')}</DialogAction>
      </div>
    </form>
  </Modal>
}
