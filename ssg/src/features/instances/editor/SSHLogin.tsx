import { useId, useState } from 'react'
import { useTranslation } from '../../../shared/i18n'
import { defaultTarget, formatLogin, parseLogin, type LoginTarget } from './settings'

export default function SSHLogin({ target, change }: {
  target: LoginTarget
  change: (patch: Partial<LoginTarget>) => void
}) {
  const { t } = useTranslation()
  const hint = useId()
  // Preserve the user's spelling and caret while editing a command.
  const [draft, setDraft] = useState<string>()
  const [focused, setFocused] = useState(false)
  const invalid = !focused && !!draft && !parseLogin(draft)
  function edit(patch: Partial<LoginTarget>) {
    setDraft(undefined)
    change(patch)
  }

  return (
    <div>
      <label className="field">
        <span className="field-label">{t('SSH login command')}</span>
        <input
          placeholder="ssh -p 12345 root@server.com"
          spellCheck={false}
          autoCapitalize="none"
          autoComplete="off"
          value={draft ?? formatLogin(target)}
          aria-invalid={invalid}
          aria-describedby={invalid ? hint : undefined}
          onFocus={() => setFocused(true)}
          onBlur={() => setFocused(false)}
          onChange={(e) => {
            const command = e.target.value
            setDraft(command)
            // An incomplete command must never submit the previously parsed host.
            change(parseLogin(command) ?? defaultTarget)
          }}
        />
        {invalid && (
          <small id={hint} className="ssh-error" role="alert">
            {t('Check the SSH command or fill in the details below.')}
          </small>
        )}
      </label>
      <div className="address-pair">
        <label className="field">
          <span className="field-label">{t('Server address')}</span>
          <input
            required
            spellCheck={false}
            autoCapitalize="none"
            placeholder="server.com"
            value={target.host}
            onChange={(e) => edit({ host: e.target.value })}
          />
        </label>
        <label className="field">
          <span className="field-label">{t('SSH port')}</span>
          <input
            required
            type="number"
            min={1}
            max={65535}
            value={target.port || ''}
            onChange={(e) => edit({ port: Number(e.target.value) })}
          />
        </label>
      </div>
      <label className="field">
        <span className="field-label">{t('SSH username')}</span>
        <input
          required
          autoCapitalize="none"
          spellCheck={false}
          value={target.username}
          onChange={(e) => edit({ username: e.target.value })}
        />
      </label>
    </div>
  )
}
