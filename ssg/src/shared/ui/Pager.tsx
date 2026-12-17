import { ChevronLeft, ChevronRight } from 'lucide-react'
import { useEffect } from 'react'
import { useTranslation } from '../i18n'
import './pager.css'

type Props = {
  offset: number
  limit: number
  total: number
  onChange: (offset: number) => void
}

export function Pager({ offset, limit, total, onChange }: Props) {
  const { t } = useTranslation()
  const pages = Math.ceil(total / limit)
  const page = Math.floor(offset / limit) + 1
  const last = Math.max(0, (pages - 1) * limit)
  // A deletion in another tab can remove the last page while it is open.
  useEffect(() => {
    if (offset > last) onChange(last)
  }, [offset, last, onChange])
  if (pages <= 1 || offset > last) return null
  return (
    <nav className="pager" aria-label={t('Pagination')}>
      <span className="pager-total">{t('{{count}} total', { count: total })}</span>
      <button className="icon-button" type="button" aria-label={t('Previous page')} title={t('Previous page')}
        disabled={offset === 0} onClick={() => onChange(Math.max(0, offset - limit))}>
        <ChevronLeft size={17} />
      </button>
      <span aria-live="polite">{t('Page {{page}} of {{pages}}', { page, pages })}</span>
      <button className="icon-button" type="button" aria-label={t('Next page')} title={t('Next page')}
        disabled={offset + limit >= total} onClick={() => onChange(offset + limit)}>
        <ChevronRight size={17} />
      </button>
    </nav>
  )
}
