import { useEffect, useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Check, Copy, KeyRound, Plus, Trash2, X } from 'lucide-react'
import { api, message, post } from '../../shared/api/client'
import { queryError, resource } from '../../shared/api/query'
import { localizeMessage, useTranslation } from '../../shared/i18n'
import { DialogAction, Empty, Modal, Select } from '../../shared/ui'

type Token = {
  id: string
  name: string
  access: 'read' | 'all'
  prefix: string
  expires_at: number | null
  last_used_at: number | null
}

export default function AccessTokens() {
  const { t, locale } = useTranslation()
  const tokens = useQuery({ ...resource<Token[]>(['access-tokens'], '/tokens'), gcTime: 0 })
  const [error, setError] = useState('')
  const [dialog, setDialog] = useState<'new' | 'secret' | Token | null>(null)
  const [name, setName] = useState('')
  const [access, setAccess] = useState('read')
  const [expiry, setExpiry] = useState('0')
  const [secret, setSecret] = useState('')
  const [busy, setBusy] = useState(false)
  const [copied, setCopied] = useState('')
  const address = location.origin + '/api/v1'
  useEffect(() => {
    if (!copied) return
    const timer = window.setTimeout(() => setCopied(''), 1800)
    return () => window.clearTimeout(timer)
  }, [copied])

  async function copy(value: string, id: string) {
    try {
      await navigator.clipboard.writeText(value)
      setError('')
      setCopied(id)
    } catch {
      setError('Select the text and copy it manually.')
    }
  }
  function close() {
    if (!busy) {
      setDialog(null)
      setSecret('')
      setCopied('')
      setError('')
    }
  }
  async function save() {
    setBusy(true)
    setError('')
    try {
      if (dialog === 'new') {
        const result = await api<{ token: string }>(
          '/tokens',
          post({ name, access, expires_in_days: Number(expiry) || null }),
        )
        setSecret(result.token)
        setDialog('secret')
      } else if (dialog && typeof dialog === 'object') {
        await api('/tokens/' + dialog.id, { method: 'DELETE' })
        setDialog(null)
      }
      await tokens.refetch()
    } catch (e) {
      setError(message(e))
    } finally {
      setBusy(false)
    }
  }
  const problem = error && <p className="inline-message bad" role="alert">{localizeMessage(error, t)}</p>
  const date = (seconds: number) => new Date(seconds * 1000).toLocaleString(locale, {
    dateStyle: 'medium', timeStyle: 'short',
  })

  return (
    <div className="dev-access">
      <div className="dev-toolbar">
        <div className="dev-address">
          <span>{t('API address')}</span>
          <div>
            <code>{address}</code>
            <button
              className="icon-button"
              title={t('Copy address')}
              aria-label={t(copied === 'address' ? 'Copied' : 'Copy address')}
              onClick={() => void copy(address, 'address')}
            >
              {copied === 'address' ? <Check size={16} /> : <Copy size={16} />}
            </button>
          </div>
        </div>
        <button
          className="primary"
          onClick={() => {
            setName('')
            setAccess('read')
            setExpiry('0')
            setDialog('new')
            setError('')
          }}
        >
          <Plus size={16} />
          {t('Create token')}
        </button>
      </div>
      {!dialog && problem}
      {tokens.isPending && <p className="dev-loading" role="status">{t('Loading tokens…')}</p>}
      {tokens.isError && (
        <div className="inline-message bad" role="alert">
          {localizeMessage(queryError(tokens.error), t)}
          <button className="text-button" onClick={() => void tokens.refetch()}>{t('Retry')}</button>
        </div>
      )}
      {tokens.data?.length === 0 && !tokens.isError && (
        <Empty
          icon={<KeyRound size={23} />}
          title={t('No access tokens yet')}
          detail={t('Give each tool its own token so you can turn off access individually.')}
        />
      )}
      {!!tokens.data?.length && (
        <ul className="dev-tokens" aria-label={t('Access tokens')}>
          {tokens.data.map(row => (
            <li key={row.id}>
              <div className="dev-token-name">
                <KeyRound size={17} />
                <div>
                  <strong>{row.name}</strong>
                  <code>{row.prefix}…</code>
                </div>
              </div>
              <dl>
                <div>
                  <dt>{t('Permission')}</dt>
                  <dd>{t(row.access === 'all' ? 'Full access' : 'Read only')}</dd>
                </div>
                <div>
                  <dt>{t('Last used')}</dt>
                  <dd>{row.last_used_at ? date(row.last_used_at) : t('Never used')}</dd>
                </div>
                <div>
                  <dt>{t('Expires')}</dt>
                  <dd>{row.expires_at ? date(row.expires_at) : t('No expiry')}</dd>
                </div>
              </dl>
              <button
                className="icon-button"
                aria-label={t('Revoke {{name}}', { name: row.name })}
                title={t('Revoke token')}
                onClick={() => {
                  setDialog(row)
                  setError('')
                }}
              >
                <Trash2 size={16} />
              </button>
            </li>
          ))}
        </ul>
      )}
      {dialog && (
        <Modal
          title={t(
            dialog === 'new' ? 'Create token' : dialog === 'secret' ? 'Copy your token' : 'Revoke token',
          )}
          close={close}
        >
          <form
            className="modal-body dev-form"
            onSubmit={(e) => {
              e.preventDefault()
              if (!busy && dialog !== 'secret') void save()
            }}
          >
            {dialog === 'new' ? (
              <>
                <label>
                  {t('Token name')}
                  <input
                    autoFocus
                    required
                    maxLength={80}
                    value={name}
                    onChange={(e) => setName(e.target.value)}
                    placeholder={t('My script')}
                  />
                </label>
                <div>
                  <span>{t('Permission')}</span>
                  <Select
                    fitToSpace
                    label={t('Permission')}
                    value={access}
                    onChange={setAccess}
                    options={[
                      { value: 'read', label: t('Read only') },
                      { value: 'all', label: t('Full access') },
                    ]}
                  />
                  <p>
                    {t(
                      access === 'read'
                        ? 'Browse files and jobs, and check generation settings.'
                        : 'Also upload and delete files, start jobs, and cancel them.',
                    )}
                  </p>
                </div>
                <div>
                  <span>{t('Expires')}</span>
                  <Select
                    fitToSpace
                    label={t('Expires')}
                    value={expiry}
                    onChange={setExpiry}
                    options={['0', '30', '90', '365'].map((v) => ({
                      value: v,
                      label: v === '0' ? t('No expiry') : t('{{days}} days', { days: v }),
                    }))}
                  />
                </div>
              </>
            ) : dialog === 'secret' ? (
              <>
                <p>{t('Save this token now. You can only view it once.')}</p>
                <input
                  aria-label={t('Access token')}
                  readOnly
                  value={secret}
                  onFocus={(e) => e.target.select()}
                />
                <DialogAction icon={copied === 'secret' ? Check : Copy} className="secondary" onClick={() => void copy(secret, 'secret')}>
                  {t(copied === 'secret' ? 'Copied' : 'Copy token')}
                </DialogAction>
              </>
            ) : (
              <p>{t('Tools using {{name}} will lose access immediately.', { name: dialog.name })}</p>
            )}
            {problem}
            <div className="actions end wrap">
              <DialogAction icon={dialog === 'secret' ? Check : X} className="secondary" disabled={busy} onClick={close}>
                {t(dialog === 'secret' ? 'Done' : 'Cancel')}
              </DialogAction>
              {dialog !== 'secret' && (
                <DialogAction
                  icon={dialog === 'new' ? Plus : Trash2}
                  type="submit"
                  className={dialog === 'new' ? 'primary' : 'destructive'}
                  busy={busy}
                  disabled={dialog === 'new' && !name.trim()}
                >
                  {t(dialog === 'new' ? 'Create token' : 'Revoke token')}
                </DialogAction>
              )}
            </div>
          </form>
        </Modal>
      )}
    </div>
  )
}
