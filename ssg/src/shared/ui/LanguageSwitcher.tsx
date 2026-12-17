import { Languages } from 'lucide-react'
import { useEffect, useState } from 'react'
import { changeLanguage, i18n, languagePreference, type LanguagePreference, useTranslation } from '../i18n'
import { Select } from './index'
import ChoiceGroup from './ChoiceGroup'

export default function LanguageSwitcher({ inline = false, showLabel = false }: { inline?: boolean; showLabel?: boolean }) {
  const { t, locale } = useTranslation()
  const [preference, setPreference] = useState(languagePreference)
  useEffect(() => {
    const sync = () => setPreference(languagePreference())
    window.addEventListener('storage', sync)
    return () => window.removeEventListener('storage', sync)
  }, [])
  const options = [
    { value: 'system', label: t(inline ? 'Follow system' : 'System') },
    { value: 'zh-CN', label: i18n.getFixedT('zh-CN')('Chinese'), lang: 'zh-CN' },
    { value: 'en', label: 'English', lang: 'en' },
  ]
  function choose(value: string) {
    const next = value as LanguagePreference
    setPreference(next)
    changeLanguage(next)
  }
  if (inline) return <ChoiceGroup className="settings-language" label={t('Language')} value={preference}
    options={options.map(option => ({ id: option.value, name: option.label }))} onChange={choose} />
  return (
    <div className="language-switcher">
      <Select
        label={t('Language')}
        value={preference}
        options={options}
        trigger={<>
          <Languages size={17} aria-hidden="true" />
          {showLabel && <span>{options.find(option => option.value === locale)?.label}</span>}
        </>}
        onChange={choose}
      />
    </div>
  )
}
