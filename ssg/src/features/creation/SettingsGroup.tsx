import { useTranslation } from '../../shared/i18n'
import { ChevronDown, type LucideIcon } from 'lucide-react'
import { useId, type ReactNode } from 'react'

type Props = {
  name: string
  title: string
  summary?: string
  icon: LucideIcon
  open: boolean
  toggle: () => void
  tutorial?: string
  notice?: ReactNode
  children: ReactNode
}

export default function SettingsGroup({ name, title, summary, icon: Icon, open, toggle, tutorial, notice, children }: Props) {
  const { t, locale } = useTranslation()
  const id = useId()
  const guide = locale === 'en'
    ? tutorial?.replace('https://docs.comfy.org/zh/tutorials/', 'https://docs.comfy.org/tutorials/')
    : tutorial

  return (
    <section className="settings-group" data-settings-group={name}>
      <div className="settings-group-heading">
        <h3>
          <button type="button" aria-controls={id} aria-expanded={open} onClick={toggle}>
            <Icon className="settings-group-icon" size={16} aria-hidden="true" />
            <span className="settings-group-title">{title}</span>
            {summary && <small title={summary}>{summary}</small>}
            <ChevronDown size={15} className={open ? 'rotated' : ''} aria-hidden="true" />
          </button>
        </h3>
        {notice}
        {guide && <a className="text-button model-tutorial" href={guide} target="_blank" rel="noreferrer">
          {t('View usage tutorial ↗')}
        </a>}
      </div>
      <div id={id} className="settings-group-body" hidden={!open}>{children}</div>
    </section>
  )
}
