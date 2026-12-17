import { useEngineStatus } from './queries'
import { Check, Cloud, Laptop } from 'lucide-react'
import { engineLabels } from './scenes'
import type { Instance, InstanceList } from './types'
import { useTranslation } from '../../shared/i18n'

function Card({
  item,
  selected,
  active,
  select,
}: {
  item: Instance
  selected: boolean
  active: boolean
  select: () => void
}) {
  const { t } = useTranslation()
  const { query: probe } = useEngineStatus(item, active ? false : 'other')
  const e = probe.data
  const Icon = item.kind === 'local' ? Laptop : Cloud
  return (
    <button type="button" className="env-card" aria-pressed={selected} onClick={select}>
      <span className="env-symbol">
        <Icon size={20} />
      </span>
      <span>
        <strong>{item.id === 'default' ? t(item.name) : item.name}</strong>
        <small>
          {probe.isError ? t('Cannot connect') : e ? t(engineLabels[e.status]) : t('Connecting')}
          {e?.device ? ' · ' + e.device : ''}
          {e?.vram_free ? ' · ' + t('{{size}} GB free', { size: (e.vram_free / 1024 ** 3).toFixed(1) }) : ''}
        </small>
      </span>
      {active && <Check size={17} aria-label={t('Currently Using')} />}
    </button>
  )
}

export default function InstanceCards({
  list,
  selected,
  select,
}: {
  list: InstanceList
  selected: string
  select: (id: string) => void
}) {
  const { t } = useTranslation()
  return (
    <div className="env-list">
      {['local', 'remote'].map((kind) => {
        const items = list.instances.filter((i) => i.kind === kind)
        return (
          items.length > 0 && (
            <section key={kind}>
              <h3>{t(kind === 'local' ? 'This computer' : 'Cloud computers')}</h3>
              <div>
                {items.map((item) => (
                  <Card
                    key={item.id}
                    item={item}
                    selected={item.id === selected}
                    active={item.id === list.active_id}
                    select={() => select(item.id)}
                  />
                ))}
              </div>
            </section>
          )
        )
      })}
    </div>
  )
}
