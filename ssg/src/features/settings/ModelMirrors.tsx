import { Check, Pencil, Plus, Trash2, X } from 'lucide-react'
import { useId, useState, type FormEvent } from 'react'
import { useTranslation } from '../../shared/i18n'
import { DialogAction, Modal } from '../../shared/ui'
import { hfMirror, mirrorName, normalizeMirror, type Mirror } from '../models/files'
import { useMirrors } from '../models/useMirrors'

export default function ModelMirrors() {
  const { t } = useTranslation()
  const [mirrors, setMirrors] = useMirrors()
  const [draft, setDraft] = useState<Mirror & { original?: string }>()
  const [removing, setRemoving] = useState<Mirror>()
  const [error, setError] = useState('')
  const errorId = useId()
  const hintId = useId()
  const base = draft && normalizeMirror(draft.base)

  function edit(item?: Mirror) {
    setError('')
    setDraft({
      original: item?.base,
      base: item?.base ?? '',
      name: item && item.name !== mirrorName(item.base) ? item.name : '',
    })
  }

  function save(event: FormEvent) {
    event.preventDefault()
    if (!draft) return
    if (!base) {
      setError('Enter an HTTP or HTTPS mirror address without login details, a query or a fragment.')
      return
    }
    if (mirrors.some(item => item.base === base && item.base !== draft.original)) {
      setError('This mirror address is already saved.')
      return
    }
    const mirror = { base, name: draft.name.trim() || mirrorName(base) }
    setMirrors(draft.original
      ? mirrors.map(item => item.base === draft.original ? mirror : item)
      : [...mirrors, mirror])
    setDraft(undefined)
  }

  return <section className="model-mirrors">
    <div className="field-line">
      <h3>{t('Hugging Face mirrors')}</h3>
      <DialogAction className="text-button" icon={Plus} onClick={() => edit()}>{t('Add mirror')}</DialogAction>
    </div>
    <p>{t('Choose a saved mirror when downloading models from Hugging Face.')}</p>
    {mirrors.map(item => <div key={item.base} className="mirror-row">
      <div>
        <strong dir="auto" title={item.name}>{item.name}</strong>
        <small dir="ltr" title={item.base}>{item.base}</small>
      </div>
      <DialogAction icon={Pencil} className="icon-button" title={t('Edit mirror')}
        aria-label={t('Edit mirror') + ' ' + item.name} onClick={() => edit(item)} />
      <DialogAction icon={Trash2} className="icon-button" title={t('Remove mirror')}
        aria-label={t('Remove mirror') + ' ' + item.name} onClick={() => setRemoving(item)} />
    </div>)}
    {!mirrors.some(item => item.base === hfMirror.base) && <div className="mirror-preset">
      <DialogAction icon={Plus} className="small-button" onClick={() => setMirrors([...mirrors, hfMirror])}>
        {t('Add HF Mirror')}
      </DialogAction>
      <small dir="ltr">{hfMirror.base}</small>
    </div>}
    {draft && <Modal title={t(draft.original ? 'Edit mirror' : 'Add mirror')} close={() => setDraft(undefined)}>
      <form className="modal-body" onSubmit={save} noValidate>
        <label className="field">
          <span className="field-label">{t('Mirror address')}</span>
          <input type="url" dir="ltr" autoFocus required autoComplete="off" spellCheck={false}
            value={draft.base} placeholder="https://example.com/hg"
            aria-label={t('Mirror address')} aria-invalid={!!error} aria-describedby={error ? errorId : hintId}
            onChange={e => { setDraft({ ...draft, base: e.target.value }); setError('') }} />
          <small id={hintId}>{t('Include the full path if the address ends in a folder like /hg.')}</small>
        </label>
        <label className="field">
          <span className="field-label">{t('Name')}{t(' (optional)')}</span>
          <input value={draft.name} dir="auto" placeholder={base ? mirrorName(base) : t('Use the address')}
            onChange={e => setDraft({ ...draft, name: e.target.value })} />
        </label>
        {error && <p className="inline-message bad" role="alert" id={errorId}>{t(error)}</p>}
        <div className="actions end">
          <DialogAction className="secondary" icon={X} onClick={() => setDraft(undefined)}>{t('Cancel')}</DialogAction>
          <DialogAction className="primary" icon={Check} type="submit" disabled={!draft.base.trim()}>{t('Save')}</DialogAction>
        </div>
      </form>
    </Modal>}
    {removing && <Modal title={t('Remove “{{name}}”?', { name: removing.name })} close={() => setRemoving(undefined)}>
      <div className="modal-body">
        <p className="prompt-text" dir="ltr">{removing.base}</p>
        <div className="actions end">
          <DialogAction className="secondary" icon={X} onClick={() => setRemoving(undefined)}>{t('Cancel')}</DialogAction>
          <DialogAction className="destructive" icon={Trash2} onClick={() => {
            setMirrors(mirrors.filter(item => item.base !== removing.base))
            setRemoving(undefined)
          }}>{t('Remove')}</DialogAction>
        </div>
      </div>
    </Modal>}
  </section>
}
