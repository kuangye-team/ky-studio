import { localizeMessage, useTranslation } from '../../shared/i18n'
import { ArrowRight, Eye, EyeOff, LoaderCircle, LockKeyhole, RotateCw, UserRound, X } from 'lucide-react'
import { useEffect, useRef, useState, type FormEvent, type ReactNode } from 'react'
import { api, ApiError, message, post, sessionExpiredEvent } from '../../shared/api/client'
import ThemeSwitcher from '../../shared/ui/ThemeSwitcher'
import { windowDragRegion } from '../../shared/desktop'
import LanguageSwitcher from '../../shared/ui/LanguageSwitcher'
import './auth.css'

type Session =
  | { authenticated: true; setup_required: false; username: string }
  | { authenticated: false; setup_required: boolean; username: null }

const signedOut: Session = { authenticated: false, setup_required: false, username: null }

export interface WorkspaceSession {
  username: string
  firstRun: boolean
  logout: () => void
  rename: (name: string) => void
}

function AccountForm({ setup, notice, onSession, onExisting }: {
  setup: boolean
  notice: string
  onSession: (next: Session) => void
  onExisting: () => void
}) {
  const { t } = useTranslation()
  const [visible, setVisible] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [invalid, setInvalid] = useState('')
  const usernameInput = useRef<HTMLInputElement>(null)
  const passwordInput = useRef<HTMLInputElement>(null)
  const confirmationInput = useRef<HTMLInputElement>(null)

  async function submit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault()
    if (busy) return
    const username = usernameInput.current!.value.trim()
    const password = passwordInput.current!.value
    setError('')
    setInvalid('')
    if (!username || Array.from(username).length > 64) {
      setInvalid('username')
      setError(username ? 'Use up to 64 characters for your username.' : 'Enter your username.')
      usernameInput.current?.focus()
      return
    }
    const passwordLength = Array.from(password).length
    if (!password || passwordLength < 8 || passwordLength > 128) {
      setInvalid('password')
      setError(setup ? 'Use 8 to 128 characters for your password.' : password ? 'Invalid username or password.' : 'Enter your password.')
      passwordInput.current?.focus()
      return
    }
    if (setup && password !== confirmationInput.current?.value) {
      setInvalid('confirmation')
      setError('The passwords do not match.')
      confirmationInput.current?.focus()
      return
    }
    setBusy(true)
    try {
      const next = await api<Session>(setup ? '/auth/setup' : '/auth/login', post({ username, password }))
      onSession(next)
    } catch (reason) {
      if (setup && reason instanceof ApiError && reason.status === 409) onExisting()
      else setError(message(reason))
    } finally {
      setBusy(false)
    }
  }

  return (
    <>
      <h1>{setup ? t('Get started') : t('Welcome back')}</h1>
      <p className="account-lead">{setup ? t('Choose a username and password.') : t('Sign in to pick up where you left off.')}</p>
      <form className="account-form" noValidate onSubmit={submit}>
        <div className="account-field">
          <label htmlFor="account-username">{t('Username')}</label>
          <div className="account-input">
            <UserRound size={18} aria-hidden="true" />
            <input id="account-username" name="username" required ref={usernameInput} autoComplete="username"
              autoCapitalize="none" spellCheck={false} placeholder={t('Enter your username')}
              aria-invalid={invalid === 'username'} aria-describedby={invalid === 'username' ? 'account-error' : undefined} />
          </div>
        </div>
        <div className="account-field">
          <label htmlFor="account-password">{t('Password')}</label>
          <div className="account-input">
            <LockKeyhole size={18} aria-hidden="true" />
            <input id="account-password" name="password" type={visible ? 'text' : 'password'} ref={passwordInput}
              required autoComplete={setup ? 'new-password' : 'current-password'} placeholder={setup ? t('At least 8 characters') : t('Enter your password')}
              aria-invalid={invalid === 'password'} aria-describedby={invalid === 'password' ? 'account-error' : undefined} />
            <button type="button" className="account-reveal" aria-label={visible ? t('Hide password') : t('Show password')}
              aria-pressed={visible} onClick={() => setVisible((value) => !value)}>
              {visible ? <EyeOff size={18} /> : <Eye size={18} />}
            </button>
          </div>
        </div>
        {setup && <div className="account-field">
          <label htmlFor="account-confirmation">{t('Confirm password')}</label>
          <div className="account-input">
            <LockKeyhole size={18} aria-hidden="true" />
            <input id="account-confirmation" name="confirmation" required type={visible ? 'text' : 'password'}
              autoComplete="new-password" placeholder={t('Re-enter your password')} ref={confirmationInput}
              aria-invalid={invalid === 'confirmation'} aria-describedby={invalid === 'confirmation' ? 'account-error' : undefined} />
          </div>
        </div>}
        {(error || notice) && <p id="account-error" className="account-error" role="alert">{localizeMessage(error || notice, t)}</p>}
        <button className="account-submit" type="submit" disabled={busy}>
          <span>{busy ? t('Please wait…') : setup ? t('Create account') : t('Sign in')}</span>
          {busy ? <LoaderCircle className="account-spinner" size={18} /> : <ArrowRight size={19} />}
        </button>
      </form>
    </>
  )
}

export default function AuthGate({ children, signedOutContent }: {
  children: (session: WorkspaceSession) => ReactNode
  signedOutContent?: ReactNode
}) {
  const { t } = useTranslation()
  const [session, setSession] = useState<(Session & { firstRun?: boolean }) | null>(null)
  const [loadError, setLoadError] = useState('')
  const [attempt, setAttempt] = useState(0)
  const [notice, setNotice] = useState('')
  const loggingOut = useRef(false)

  useEffect(() => {
    const controller = new AbortController()
    api<Session>('/auth/session', { signal: controller.signal, cache: 'no-store' })
      .then((next) => {
        if (controller.signal.aborted) return
        if (next.authenticated || next.setup_required) setNotice('')
        setSession(next)
      })
      .catch((error) => { if (!controller.signal.aborted) setLoadError(message(error)) })
    return () => controller.abort()
  }, [attempt])

  useEffect(() => {
    if (!session?.authenticated) return
    const expired = () => {
      setNotice('Your session expired. Sign in again.')
      setSession(null)
      setAttempt((n) => n + 1)
    }
    window.addEventListener(sessionExpiredEvent, expired, { once: true })
    return () => window.removeEventListener(sessionExpiredEvent, expired)
  }, [session?.authenticated])

  async function logout() {
    if (loggingOut.current) return
    loggingOut.current = true
    try {
      await api('/auth/logout', { method: 'POST' })
      setNotice('')
      setSession(signedOut)
    } catch (error) {
      setNotice(message(error))
    } finally {
      loggingOut.current = false
    }
  }

  if (session?.authenticated) return <>
    {children({
      username: session.username,
      firstRun: !!session.firstRun,
      logout,
      rename: username => setSession({ ...session, username }),
    })}
    {notice && <div className="account-toast" role="alert">
      {localizeMessage(notice, t)}
      <button aria-label={t('Dismiss message')} onClick={() => setNotice('')}><X size={16} /></button>
    </div>}
  </>

  if (!session && !loadError) return null

  return (
    <div className="account-screen" onScroll={!window.__SKIFF_DESKTOP__ ? undefined : event => {
      const screen = event.currentTarget
      screen.toggleAttribute('data-scrolled', screen.scrollTop > 0)
    }}>
      {signedOutContent}
      <header className="account-header" data-tauri-drag-region={windowDragRegion}>
        <div className="account-language"><LanguageSwitcher showLabel /><ThemeSwitcher /></div>
      </header>
      <main className="account-frame">
        <section className="account-content" aria-label={t('Workspace account')}>
          <p className="account-kicker">{t('AI Workspace')}</p>
          {session ? (
            <AccountForm key={session.setup_required ? 'setup' : 'login'} setup={session.setup_required}
              notice={notice} onSession={(next) => {
                setNotice('')
                setSession({ ...next, firstRun: session.setup_required })
              }}
              onExisting={() => {
                setNotice('Your workspace account is ready. Sign in to continue.')
                setSession(null)
                setAttempt((n) => n + 1)
              }} />
          ) : <>
            <h1>{t('Cannot connect')}</h1>
            <p role="alert" className="account-lead">{localizeMessage(loadError, t)}</p>
            <button className="account-submit" onClick={() => { setLoadError(''); setAttempt((n) => n + 1) }}>
              {t('Reconnect')} <RotateCw size={17} />
            </button>
          </>}
        </section>
      </main>
    </div>
  )
}
