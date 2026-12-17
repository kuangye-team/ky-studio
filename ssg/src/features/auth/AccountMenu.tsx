import { ChevronDown, LogOut, UserRound } from 'lucide-react'
import { useEffect, useId, useRef, useState } from 'react'
import { useTranslation } from '../../shared/i18n'
import './account-menu.css'

export default function AccountMenu({ username, openAccount, logout }: {
  username: string
  openAccount: () => void
  logout: () => void
}) {
  const { t } = useTranslation()
  const id = useId()
  const container = useRef<HTMLDivElement>(null)
  const toggle = useRef<HTMLButtonElement>(null)
  const [active, setActive] = useState<number | null>(null)
  const open = active !== null
  const items = [
    { label: t('Account settings'), icon: UserRound, action: openAccount, dialog: true },
    { label: t('Sign out'), icon: LogOut, action: logout },
  ]

  useEffect(() => {
    if (!open) return
    function dismiss(event: PointerEvent) {
      if (!container.current?.contains(event.target as Node)) setActive(null)
    }
    window.addEventListener('pointerdown', dismiss)
    return () => window.removeEventListener('pointerdown', dismiss)
  }, [open])

  useEffect(() => {
    if (active !== null) container.current?.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')[active]?.focus()
  }, [active])

  function close() {
    setActive(null)
    toggle.current?.focus()
  }

  return <div className="account-menu" ref={container}
    onMouseDown={event => {
      // Keep WebKit from blurring the menu before a button click.
      if (open && event.button === 0 && (event.target as Element).closest('button')) event.preventDefault()
    }}
    onKeyDown={event => {
      const count = items.length
      if (event.key === 'ArrowDown') setActive(active === null ? 0 : (active + 1) % count)
      else if (event.key === 'ArrowUp') setActive(active === null ? count - 1 : (active + count - 1) % count)
      else if (open && event.key === 'Home') setActive(0)
      else if (open && event.key === 'End') setActive(count - 1)
      else if (open && event.key === 'Escape') close()
      else return
      event.preventDefault()
      event.stopPropagation()
    }}>
    <button type="button" className="account-trigger" ref={toggle}
      title={username} aria-label={`${t('Current account')} ${username}`}
      aria-haspopup="menu" aria-expanded={open} aria-controls={open ? id : undefined}
      onClick={() => open ? close() : setActive(0)}>
      <span className="account-avatar" aria-hidden="true">{Array.from(username)[0]?.toUpperCase()}</span>
      <span className="account-name">{username}</span>
      <ChevronDown size={15} aria-hidden="true" />
    </button>
    {open && <div className="select-list">
      <div className="select-group">{username}</div>
      <div id={id} role="menu" aria-label={t('Current account')}
        onBlur={event => {
          if (!event.currentTarget.contains(event.relatedTarget)) setActive(null)
        }}>
        {items.map(({ label, icon: Icon, action, dialog }) => (
          <button key={label} type="button" role="menuitem" tabIndex={-1} aria-haspopup={dialog ? 'dialog' : undefined} onClick={() => {
            close()
            action()
          }}>
            <Icon size={16} aria-hidden="true" />{label}
          </button>
        ))}
      </div>
    </div>}
  </div>
}
