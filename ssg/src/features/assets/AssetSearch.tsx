import { Search } from 'lucide-react'
import { localizeMessage, useTranslation } from '../../shared/i18n'
import { message } from '../../shared/api/client'
import type { useAssets } from './queries'

export function AssetSearch({ value, onChange }: { value: string; onChange: (value: string) => void }) {
  const { t } = useTranslation()
  return (
    <label className="search-field">
      <Search size={15} />
      <input type="search" aria-label={t('Search media')} placeholder={t('Search media')}
        value={value} onChange={event => onChange(event.target.value)} />
    </label>
  )
}

export function AssetStatus({ query }: { query: ReturnType<typeof useAssets> }) {
  const { t } = useTranslation()
  if (query.isPending) return <p className="field-help" role="status">{t('Loading media…')}</p>
  if (!query.error) return null
  return (
    <div className="inline-message bad" role="alert">
      {localizeMessage(message(query.error), t)}
      <button type="button" className="small-button" onClick={() => void query.refetch()}>{t('Retry')}</button>
    </div>
  )
}
