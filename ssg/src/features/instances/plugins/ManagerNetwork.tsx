import { useState } from 'react'
import { useTranslation } from '../../../shared/i18n'
import { Select } from '../../../shared/ui'

export const networkModes: Record<string, string> = {
  public: 'Online',
  personal_cloud: 'Personal cloud',
  private: 'Private registry',
  offline: 'Offline',
}

export interface NetworkStatus {
  current: string | null
  saved: string | null
  editable: boolean
  running: boolean
}

export function NetworkNote({ mode }: { mode: string }) {
  const { t } = useTranslation()
  if (mode === 'personal_cloud')
    return <p className="field-help">{t('Personal cloud allows more changes from other devices. Use it only on a private, protected instance.')}</p>
  if (mode === 'private')
    return <p className="field-help">{t('Online installation from the public registry is unavailable in private mode.')}</p>
  return null
}

export default function ManagerNetwork({
  status, disabled, saving, save,
}: {
  status: NetworkStatus
  disabled: boolean
  saving: boolean
  save: (mode: string) => Promise<boolean>
}) {
  const { t } = useTranslation()
  const [draft, setDraft] = useState('')
  const { current, saved, editable, running } = status
  const configured = saved || current || ''
  const mode = draft || configured
  const changed = mode !== configured
  const pending = saved && current && saved !== current
  const label = (value: string) => t(Object.hasOwn(networkModes, value) ? networkModes[value] : 'Unknown')
  return (
    <div className="manager-network">
      <div>
        <h3>{t('Plugin manager network')}</h3>
        <p className="field-help" role="status">
          {current
            ? t('Currently using {{mode}}', { mode: label(current) })
            : saved
              ? t('Saved mode is {{mode}}', { mode: label(saved) })
              : t('Could not read the network setting.')}
          {pending && ' ' + t('Restart ComfyUI to switch to {{mode}}.', { mode: label(saved) })}
          {!current && saved && running && ' ' + t('Restart ComfyUI to apply changes.')}
        </p>
        {!editable && <p className="field-help">{t('To change this setting, connect to a writable installation folder locally or over SSH.')}</p>}
      </div>
      {editable && (
        <div className="manager-network-controls">
          <Select
            label={t('Plugin manager network')}
            value={mode}
            disabled={disabled}
            fitToSpace
            placeholder={t('Choose a mode')}
            options={Object.entries(networkModes).map(([value, name]) => ({ value, label: t(name) }))}
            onChange={setDraft}
          />
          <button
            type="button"
            className="small-button"
            disabled={!changed || disabled}
            onClick={async () => { if (await save(mode)) setDraft('') }}
          >
            {t(saving ? 'Saving...' : 'Save')}
          </button>
        </div>
      )}
      {changed && <NetworkNote mode={mode} />}
    </div>
  )
}
