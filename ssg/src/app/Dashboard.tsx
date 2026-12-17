import { useState, type ReactNode } from 'react'
import {
  CalendarDays,
  ChevronRight,
  Clapperboard,
  Film,
  Images,
  ImagePlay,
  ImagePlus,
  Mic,
  Music2,
  Scissors,
  SlidersHorizontal,
  Speech,
  WandSparkles,
  type LucideIcon,
} from 'lucide-react'
import { useTranslation } from '../shared/i18n'
import { toolCategories, modes, type ToolCategory } from '../features/creation/modes'
import type { Mode } from '../features/creation/types'
import './dashboard.css'

const modeIcons: Record<Mode, LucideIcon> = {
  t2i: ImagePlus, r2i: Images, i2i: WandSparkles,
  t2v: Clapperboard, i2v: ImagePlay, r2v: Film, s2v: Speech, v2v: Scissors,
  tts: Speech, vc: Mic, vd: SlidersHorizontal, t2m: Music2,
}

const groups = toolCategories.map(category => ({
  ...category,
  tools: modes.filter(mode => mode.kind === category.id),
}))
const filters = [{ id: 'all', label: 'All' }, ...toolCategories] as const

export function Dashboard({ create, environment }: { create: (mode: Mode) => void; environment?: ReactNode }) {
  const { t, locale } = useTranslation()
  const [filter, setFilter] = useState<ToolCategory | 'all'>('all')
  const visibleGroups = groups.filter(group => filter === 'all' || group.id === filter)
  const today = new Date().toLocaleDateString(locale, { month: 'long', day: 'numeric', weekday: 'long' })
  return (
    <div className="dashboard">
      <header className="dashboard-heading">
        <h1>
          {t('Creation Workspace')}
          {locale === 'zh-CN' && <span className="skiff-seal" aria-hidden="true">{t('Skiff')}</span>}
        </h1>
        <span className="dashboard-date"><CalendarDays size={15} aria-hidden="true" />{today}</span>
      </header>
      {environment}
      <div className="filter-tabs dashboard-filters" role="group" aria-label={t('Tool Category')}>
        {filters.map(({ id, label }) => (
          <button key={id} type="button" aria-pressed={filter === id} onClick={() => setFilter(id)}>
            {t(label)}
          </button>
        ))}
      </div>
      <div className="dashboard-groups">
        {visibleGroups.map(({ id, title, tools }) => (
          <section
            key={id}
            className="dashboard-section"
            data-kind={id}
            aria-labelledby={'tools-' + id}
          >
            <h2 id={'tools-' + id}>{t(title)}</h2>
            <div className="tool-list">
              {tools.map(mode => {
                const Icon = modeIcons[mode.id]
                return (
                  <button className="tool-link" key={mode.id} type="button" onClick={() => create(mode.id)}>
                    <span className="tool-symbol" aria-hidden="true"><Icon size={20} /></span>
                    <span className="tool-description">
                      <strong>{t(mode.title)}</strong>
                      <small>{t(mode.description)}</small>
                    </span>
                    <ChevronRight className="tool-open" size={16} aria-hidden="true" />
                  </button>
                )
              })}
            </div>
          </section>
        ))}
      </div>
    </div>
  )
}
