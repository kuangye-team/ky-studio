import { useTranslation } from '../i18n'

export default function BrandWordmark({ showEnglishName = false }: { showEnglishName?: boolean }) {
  const { t, locale } = useTranslation()
  return <span className="skiff-brand">
    <svg width="30" height="30" aria-hidden="true">
      <use href="/app-icon.svg#skiff" />
    </svg>
    <b>
      {t('Skiff')}
      {showEnglishName && locale === 'zh-CN' && <span lang="en">{t('(Skiff)')}</span>}
    </b>
  </span>
}
