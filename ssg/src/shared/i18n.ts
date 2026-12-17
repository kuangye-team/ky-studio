import { createInstance } from 'i18next'
import { initReactI18next, useTranslation as useReactTranslation } from 'react-i18next'
import chinese from '../locales/zh-CN.json'
import metadata from '../locales/metadata.zh-CN.json'
import messages from '../locales/messages.zh-CN.json'
import licenses from '../locales/licenses.zh-CN.json'
import licenseUI from '../locales/license-ui.zh-CN.json'
import settings from '../locales/settings.zh-CN.json'
import about from '../locales/about.zh-CN.json'
import { readPreference, writePreference } from './preferences'

export type LanguagePreference = 'system' | 'zh-CN' | 'en'
type Locale = Exclude<LanguagePreference, 'system'>
type Values = Record<string, string | number | undefined>
export type Translate = (text: string, values?: Values) => string

const preferenceKey = 'studio-language'
export const i18n = createInstance()

function systemLocale(): Locale {
  for (const language of navigator.languages) {
    const base = language.toLowerCase().split('-')[0]
    if (base === 'zh') return 'zh-CN'
    if (base === 'en') return 'en'
  }
  return 'en'
}

function readLanguagePreference(): LanguagePreference {
  const stored = readPreference<string>(preferenceKey, '')
  return stored === 'en' || stored === 'zh-CN' ? stored : 'system'
}

let preference = readLanguagePreference()
export const languagePreference = () => preference
const activeLocale = () => preference === 'system' ? systemLocale() : preference

export function changeLanguage(next: LanguagePreference) {
  preference = next
  writePreference(preferenceKey, next)
  void i18n.changeLanguage(activeLocale())
}

void i18n.use(initReactI18next).init({
  lng: activeLocale(),
  fallbackLng: 'en',
  resources: {
    en: { translation: {} },
    'zh-CN': { translation: { ...metadata, ...messages, ...chinese, ...licenses, ...licenseUI, ...settings, ...about } },
  },
  keySeparator: false,
  nsSeparator: false,
  initAsync: false,
  interpolation: { escapeValue: false, skipOnVariables: true },
})

const translate: Translate = (text, values) => i18n.t(text, { replace: values })

// Keep messages in their source language until they are displayed.
export const sourceMessage: Translate = (text, values) => i18n.t(text, { lng: 'en', replace: values })

function updateDocument(language: string) {
  document.documentElement.lang = language
  document.title = translate('Skiff · AI Workspace')
  document.getElementById('page-loading')?.setAttribute('aria-label', translate('Opening the workspace…'))
}

i18n.on('languageChanged', updateDocument)
updateDocument(i18n.language)
window.addEventListener('languagechange', () => {
  if (preference === 'system') void i18n.changeLanguage(systemLocale())
})
window.addEventListener('storage', (event) => {
  if (event.key === preferenceKey || event.key === null) {
    preference = readLanguagePreference()
    void i18n.changeLanguage(activeLocale())
  }
})

export function useTranslation() {
  const { t, i18n: current } = useReactTranslation()
  const localize: Translate = (text, values) => t(text, { replace: values })
  return { t: localize, locale: current.language }
}

const variables = /{{(\w+)}}/g
const regexCharacters = /[.*+?^${}()|[\]\\]/g
const escapeRegex = (text: string) => text.replace(regexCharacters, '\\$&')

const messagePatterns = [...Object.keys(messages), ...Object.keys(chinese)].flatMap((template) => {
  const placeholders = [...template.matchAll(variables)]
  if (!placeholders.length) return []
  let start = 0
  let pattern = '^'
  for (const placeholder of placeholders) {
    pattern += escapeRegex(template.slice(start, placeholder.index)) + '([\\s\\S]*?)'
    start = placeholder.index + placeholder[0].length
  }
  pattern += escapeRegex(template.slice(start)) + '$'
  return [{ template, pattern: new RegExp(pattern), names: placeholders.map((match) => match[1]) }]
})

export function localizeMessage(text: string, t: Translate): string {
  if (!text || i18n.language === 'en') return text
  if (Object.hasOwn(messages, text) || Object.hasOwn(chinese, text)) return t(text)
  for (const { template, pattern, names } of messagePatterns) {
    const match = pattern.exec(text)
    if (match) {
      const values = Object.fromEntries(names.map((name, index) => {
        const value = match[index + 1]
        if (name === 'reason') return [name, localizeMessage(value, t)]
        return [name, name === 'label' || name === 'kind' ? t(value) : value]
      }))
      return t(template, values)
    }
  }
  return text.includes('\n') ? text.split('\n').map(line => t(line)).join('\n') : t(text)
}
