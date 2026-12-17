import * as Tabs from '@radix-ui/react-tabs'
import { ArrowUpRight, BookOpen, ChevronLeft, ChevronRight, Download, Info, Package, RefreshCw, Settings2, ShieldCheck } from 'lucide-react'
import { useState } from 'react'
import { useTranslation } from '../../shared/i18n'
import { DialogAction, Modal } from '../../shared/ui'
import BrandWordmark from '../../shared/ui/BrandWordmark'
import LanguageSwitcher from '../../shared/ui/LanguageSwitcher'
import { ThemePicker } from '../../shared/ui/ThemeSwitcher'
import LegalContent from '../about/LegalContent'
import Components from './Components'
import { Contact, releasesUrl } from './Contact'
import ModelMirrors from './ModelMirrors'
import { updateStatus } from './UpdateDialog'
import type { Updates } from './updates'
import './settings.css'

const documents = {
  licenses: { title: 'Licenses & credits', icon: BookOpen },
  privacy: { title: 'Privacy', icon: ShieldCheck },
} as const
type DocumentPage = keyof typeof documents
export type SettingsPage = 'general' | 'components' | 'about' | DocumentPage

function General({ updates }: { updates: Updates }) {
  const { t } = useTranslation()
  const { desktop, data, pending, setAutomatic, commandError } = updates
  return <>
    <LanguageSwitcher inline />
    <h3>{t('Appearance')}</h3>
    <ThemePicker />
    <ModelMirrors />
    {desktop && data?.enabled && <>
      <button className="auto-update" role="switch" aria-checked={data.automatic}
        disabled={pending} onClick={() => setAutomatic(!data.automatic)}>
        {t('Check for updates at startup')}<i aria-hidden="true" />
      </button>
      {commandError && <p className="inline-message bad" role="alert">{t(commandError)}</p>}
    </>}
  </>
}

function Version({ updates, busy }: { updates: Updates; busy: boolean }) {
  const { t } = useTranslation()
  const { data, desktop, version, available, installing, pending, check, requestInstall, commandError } = updates
  const disabled = desktop && data && !data.enabled
  const release = (desktop || updates.downloadOnly) && available ? releasesUrl + '/tag/v' + available : releasesUrl
  return <>
    <div className="about-release">
      <div>
        <strong>{t(desktop ? 'Desktop app' : 'Web app')}{version && ' v' + version}</strong>
        <a className="text-button" href={release} target="_blank" rel="noopener noreferrer">
          {t('Release notes')}<ArrowUpRight size={14} />
        </a>
      </div>
      {updates.downloadOnly ? <a className="primary" href={release} target="_blank" rel="noopener noreferrer">
        <ArrowUpRight size={15} aria-hidden="true" />{t('View downloads')}
      </a> : !disabled && <DialogAction className="primary" icon={available && desktop ? Download : RefreshCw}
        busy={pending} disabled={!!available && busy}
        onClick={available ? requestInstall : check}>
        {available ? t(desktop ? 'Update and restart' : 'Reload workspace') : t(installing ? 'Updating…' : 'Check for updates')}
      </DialogAction>}
    </div>
    <div role="status" className={'release-status' + (available ? ' ready' : '')}>
      {updateStatus(updates, t)}
      {available && !updates.downloadOnly && <small>{busy ? t('Wait for active jobs to finish before updating.')
        : t(desktop ? 'Save your work before restarting.' : 'Save your work before reloading.')}</small>}
    </div>
    {commandError && !busy && <p className="inline-message bad" role="alert">{t(commandError)}</p>}
  </>
}

export default function SettingsDialog({ initialPage, close, updates, busy }: {
  initialPage: SettingsPage
  close: () => void
  updates: Updates
  busy: boolean
}) {
  const { t } = useTranslation()
  const [page, setPage] = useState(initialPage)
  const legal = page === 'licenses' || page === 'privacy'
  const back = () => setPage('about')
  return <Modal title={legal ? t(documents[page].title) : t('Settings')} close={close}
    className="settings-dialog" onEscape={legal ? back : close}
    headerAction={legal && <button className="icon-button settings-back" onClick={back} aria-label={t('Back')}>
      <ChevronLeft size={21} />
    </button>}>
    {legal ? <div className="settings-body"><LegalContent page={page} /></div> :
      <Tabs.Root className="settings-tabs" value={page} onValueChange={value => setPage(value as SettingsPage)}>
        <Tabs.List aria-label={t('Settings')} className="filter-tabs">
          <Tabs.Trigger value="general"><Settings2 size={16} />{t('General')}</Tabs.Trigger>
          <Tabs.Trigger value="components"><Package size={16} />{t('Components')}</Tabs.Trigger>
          <Tabs.Trigger value="about"><Info size={16} />{t('About')}
            {updates.available && <span className="settings-dot" title={t('Update available')} />}
          </Tabs.Trigger>
        </Tabs.List>
        <Tabs.Content className="settings-body" value="general"><General updates={updates} /></Tabs.Content>
        <Tabs.Content className="settings-body" value="components"><Components desktop={updates.desktop} /></Tabs.Content>
        <Tabs.Content className="settings-body" value="about">
          <div className="about-art">
            <BrandWordmark showEnglishName />
            <p>{t('Create images, video and audio with AI.')}</p>
          </div>
          <Version updates={updates} busy={busy} />
          <div className="about-legal">
            {(Object.keys(documents) as DocumentPage[]).map(key => {
              const { title, icon: Icon } = documents[key]
              return <button key={key} className="about-row" onClick={() => setPage(key)}>
                <Icon size={17} />{t(title)}<ChevronRight size={16} />
              </button>
            })}
          </div>
          <Contact />
        </Tabs.Content>
      </Tabs.Root>}
  </Modal>
}
