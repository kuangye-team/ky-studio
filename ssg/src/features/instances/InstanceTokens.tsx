import { useQuery, useQueryClient } from '@tanstack/react-query'
import { commit, queryError } from '../../shared/api/query'
import { localizeMessage, useTranslation } from '../../shared/i18n'
import { useState, type FormEvent } from 'react'
import { ExternalLink, RefreshCw, Save, Trash2, Undo2, X } from 'lucide-react'
import { api, message, post } from '../../shared/api/client'
import type { Instance } from './types'
import { DialogAction, Modal } from '../../shared/ui'

const providers = [
  { id: 'huggingface', name: 'Hugging Face', url: 'https://huggingface.co/settings/tokens' },
  { id: 'modelscope', name: 'ModelScope', url: 'https://modelscope.cn/my/myaccesstoken' },
] as const
type Provider = (typeof providers)[number]['id']
type Status = Record<Provider, boolean>

export default function InstanceTokens({ instance, close }: { instance: Instance; close: () => void }) {
  const { t } = useTranslation()
  const path = '/instances/' + encodeURIComponent(instance.id) + '/download-tokens'
  const client = useQueryClient()
  const key = ['token-status', instance.id]
  const query = useQuery({
    queryKey: key, gcTime: 0,
    queryFn: ({ signal }) => api<Status>(path, { signal, cache: 'no-store' }),
  })
  const status = query.data
  const [edits, setEdits] = useState<Partial<Record<Provider, string>>>({})
  const [saveError, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const [saved, setSaved] = useState(false)
  const error = saveError || queryError(query.error)

  function edit(id: Provider, value?: string) {
    setError('')
    setSaved(false)
    setEdits((previous) => {
      const next = { ...previous }
      if (value === undefined) delete next[id]
      else next[id] = value
      return next
    })
  }

  async function submit(e: FormEvent) {
    e.preventDefault()
    if (busy || !Object.keys(edits).length) return
    setBusy(true)
    setError('')
    try {
      commit(client, key, await api<Status>(path, post(edits)))
      setEdits({})
      setSaved(true)
    } catch (e) {
      setError(message(e))
    } finally {
      setBusy(false)
    }
  }

  return (
    <Modal title={t('Model download token')} close={() => { if (!busy) close() }}>
      <form className="modal-body instance-form" onSubmit={submit}>
        <p className="prompt-text">{t('Token saved to «')}{instance.name}{t('"", used to download models requiring authorization.')}</p>
        <fieldset className="form-fields" disabled={busy || !status}>
          {providers.map(({ id, name, url }) => (
            <div className="field" key={id}>
              <div className="field-line">
                <label className="field-label" htmlFor={'token-' + id}>{name} {t('Access Token')}</label>
                <a className="text-button" href={url} target="_blank" rel="noopener noreferrer">
                  {t('Get token')}<ExternalLink size={13} aria-hidden="true" />
                </a>
              </div>
              <input
                type="password"
                id={'token-' + id}
                autoComplete="new-password"
                maxLength={4096}
                placeholder={status?.[id] ? t('Enter new token to replace') : t('Enter access token')}
                value={edits[id] || ''}
                onChange={(e) => edit(id, e.target.value.trim() || undefined)}
              />
              {status && <div className="field-line">
                <small>{edits[id] === '' ? t('Remove after save') : status[id] ? t('Set') : t('Not set')}</small>
                {status[id] && (
                  <DialogAction
                    icon={edits[id] === '' ? Undo2 : Trash2}
                    className="small-button"
                    aria-label={(edits[id] === '' ? t('Undo removal ') : t('Remove ')) + name + t(' token')}
                    onClick={() => edit(id, edits[id] === '' ? undefined : '')}
                  >
                    {edits[id] === '' ? t('Undo removal') : t('Remove token')}
                  </DialogAction>
                )}
              </div>}
            </div>
          ))}
        </fieldset>
        {!status && !error && <p className="field-help" role="status">{t('Reading token settings...')}</p>}
        {error && <p className="inline-message bad" role="alert">{localizeMessage(error, t)}</p>}
        {saved && <p className="inline-message good" role="status">{t('Download token settings saved.')}</p>}
        <div className="actions end wrap">
          <DialogAction icon={X} className="secondary" disabled={busy} onClick={close}>{t('Close')}</DialogAction>
          {!status && error ? (
            <DialogAction icon={RefreshCw} className="primary" onClick={() => void query.refetch()}>{t('Retry')}</DialogAction>
          ) : (
            <DialogAction icon={Save} type="submit" className="primary" busy={busy} disabled={!Object.keys(edits).length}>
              {busy ? t('Saving...') : t('Save settings')}
            </DialogAction>
          )}
        </div>
      </form>
    </Modal>
  )
}
