import { Download, RefreshCw } from 'lucide-react'
import { useEffect, useRef } from 'react'
import { useTranslation, type Translate } from '../../shared/i18n'
import { DialogAction, Modal } from '../../shared/ui'
import { formatSize } from '../../shared/utils/format'
import type { Updates } from './updates'

export function updateStatus(updates: Updates, t: Translate) {
  const { desktop, data, checking, failed, available, downloadOnly } = updates
  if (desktop && data && !data.enabled) return t('Online updates are unavailable in this build.')
  if (checking) return t('Checking for updates…')
  if (data?.status === 'downloading') {
    if (data.progress) return t('Downloading update… {{percent}}%', { percent: data.progress })
    if (data.downloaded) return t('Downloaded {{size}}', { size: formatSize(data.downloaded) })
    return t('Connecting to the update server…')
  }
  if (data?.status === 'installing') return t('Installing update…')
  if (failed) return t('Update failed. Please try again.')
  if (available) return desktop || downloadOnly ? t('Skiff v{{version}} is available.', { version: available })
    : t('A new workspace version is ready.')
  if (data?.status === 'current') return t('You’re up to date.')
  return ''
}

export function UpdateDialog({ updates, busy = false }: { updates: Updates; busy?: boolean }) {
  const { t } = useTranslation()
  const { dialog, desktop, available, checking, pending, commandError, dismiss, install } = updates
  const cancel = useRef<HTMLButtonElement>(null)
  useEffect(() => {
    if (dialog) cancel.current?.focus()
  }, [dialog])
  if (!dialog) return null

  const confirm = dialog === 'update' && !!available && !checking && !updates.downloadOnly && !updates.failed
  const title = confirm
    ? desktop ? t('Update to v{{version}}?', { version: available }) : t('Reload the workspace?')
    : t('Software update')
  function message() {
    if (dialog === 'busy' || (confirm && busy)) return t('Wait for active jobs to finish before updating.')
    if (dialog === 'failed') return t('Update failed. Please try again.')
    if (commandError) return t(commandError)
    if (confirm) return desktop ? t('Save your work first. Skiff will restart after the update.')
      : t('Save your work before reloading.')
    return updateStatus(updates, t)
  }
  return <Modal title={title} className="update-dialog" close={dismiss}>
    <p className="prompt-text" role="status">{message()}</p>
    <div className="actions end wrap">
      <button ref={cancel} className="secondary" type="button" onClick={dismiss}>{t(confirm ? 'Later' : 'Close')}</button>
      {confirm && <DialogAction className="primary" icon={desktop ? Download : RefreshCw}
        disabled={busy} busy={pending} onClick={install}>
        {t(desktop ? 'Update and restart' : 'Reload workspace')}
      </DialogAction>}
    </div>
  </Modal>
}
