import { useTranslation } from '../i18n'

export default function BrandWordmark({ showEnglishName = false }: { showEnglishName?: boolean }) {
  const { t, locale } = useTranslation()
  return <span className="skiff-brand">
    <img src="/logo.png" width="30" height="30" alt="" draggable={false} />
    <b>
      {t('Skiff')}
      {showEnglishName && locale === 'zh-CN' && <span lang="en">{t('(Skiff)')}</span>}
    </b>
  </span>
}
