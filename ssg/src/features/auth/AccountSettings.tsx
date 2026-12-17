import { Save, X } from 'lucide-react'
import { useState, type FormEvent } from 'react'
import { api, message, post } from '../../shared/api/client'
import { localizeMessage, useTranslation } from '../../shared/i18n'
import { DialogAction, Modal } from '../../shared/ui'

export default function AccountSettings({ username, close, saved }: {
  username: string
  close: () => void
  saved: (username: string) => void
}) {
  const { t } = useTranslation()
  const [name, setName] = useState(username)
  const [password, setPassword] = useState('')
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (busy) return
    const form = new FormData(event.currentTarget)
    if (password && password !== form.get('confirmation')) {
      setError('The passwords do not match.')
      return
    }
    setBusy(true)
    setError('')
    try {
      const account = await api<{ username: string }>('/auth/account', post({
        username: name.trim(),
        current_password: form.get('current_password'),
        new_password: password || undefined,
      }))
      saved(account.username)
    } catch (reason) {
      setError(message(reason))
    } finally {
      setBusy(false)
    }
  }

  return <Modal title={t('Account settings')} close={() => { if (!busy) close() }}>
    <form className="modal-body account-settings-form" onSubmit={submit}>
      <label className="field">
        <span className="field-label">{t('Username')}</span>
        <input name="username" required autoComplete="username" autoCapitalize="none" spellCheck={false}
          value={name} onChange={event => setName(event.target.value)} />
      </label>
      <label className="field">
        <span className="field-label">{t('Current password')}</span>
        <input type="password" name="current_password" required autoComplete="current-password" />
      </label>
      <label className="field">
        <span className="field-label">{t('New password (optional)')}</span>
        <input type="password" name="new_password" autoComplete="new-password" placeholder={t('At least 8 characters')}
          value={password} onChange={event => setPassword(event.target.value)} />
      </label>
      {password && <label className="field">
        <span className="field-label">{t('Confirm new password')}</span>
        <input type="password" name="confirmation" required autoComplete="new-password" />
      </label>}
      {error && <p role="alert" className="inline-message bad">{localizeMessage(error, t)}</p>}
      <div className="actions wrap">
        <DialogAction icon={X} className="secondary" disabled={busy} onClick={close}>{t('Cancel')}</DialogAction>
        <DialogAction icon={Save} type="submit" className="primary" busy={busy}
          disabled={!name.trim() || (name.trim() === username && !password)}>
          {busy ? t('Please wait…') : t('Save changes')}
        </DialogAction>
      </div>
    </form>
  </Modal>
}
