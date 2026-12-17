import { getCurrentWindow } from '@tauri-apps/api/window'
import { LogOut, PanelTopClose } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { useTranslation } from '../shared/i18n'
import { Modal } from '../shared/ui'
import './desktop-close.css'

export default function DesktopCloseDialog() {
  const { t } = useTranslation()
  const [open, setOpen] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const hideButton = useRef<HTMLButtonElement>(null)

  useEffect(() => {
    const listening = getCurrentWindow().onCloseRequested(event => {
      event.preventDefault()
      setOpen(true)
    }).catch(error => console.error('Could not listen for window close requests', error))
    return () => { void listening.then(unlisten => unlisten?.()) }
  }, [])

  useEffect(() => {
    if (open) hideButton.current?.focus()
  }, [open])

  function dismiss() {
    setOpen(false)
    setError('')
  }

  async function choose(action: 'hide' | 'quit') {
    if (busy) return
    setBusy(true)
    setError('')
    try {
      const current = getCurrentWindow()
      if (action === 'hide') await current.hide()
      // Destroying the only window exits without triggering another close request.
      else await current.destroy()
      dismiss()
    } catch {
      setError(action === 'hide' ? 'Could not hide the window. Please try again.' : 'Could not quit Skiff. Please try again.')
    } finally {
      setBusy(false)
    }
  }

  if (!open) return null
  return (
    <Modal className="desktop-close" title={t('Close window?')} close={() => { if (!busy) dismiss() }}>
      <button ref={hideButton} className="close-choice" type="button" disabled={busy} onClick={() => void choose('hide')}>
        <PanelTopClose size={20} aria-hidden="true" />
        <span>
          <strong>{t('Hide window')}</strong>
          <small>{t(window.__SKIFF_DESKTOP__ === 'windows'
            ? 'Tasks keep running. Click the Skiff icon in the system tray to return.'
            : 'Tasks keep running. Reopen Skiff to return.')}</small>
        </span>
      </button>
      <button className="close-choice quit" type="button" disabled={busy} onClick={() => void choose('quit')}>
        <LogOut size={20} aria-hidden="true" />
        <span>
          <strong>{t('Quit Skiff')}</strong>
          <small>{t('Quitting may interrupt unfinished tasks and downloads.')}</small>
        </span>
      </button>
      {error && <p role="alert">{t(error)}</p>}
    </Modal>
  )
}
