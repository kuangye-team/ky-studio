import { Check, Palette } from 'lucide-react'
import { useEffect, useSyncExternalStore } from 'react'
import { syncWindowTheme } from '../desktop'
import { useTranslation } from '../i18n'
import { readPreference, writePreference } from '../preferences'
import { loadThemeArtwork } from '../themeArtwork'
import { themes, type Theme } from '../themes'
import { Select } from './index'

const preferenceKey = 'studio-theme'
const subscribers = new Set<() => void>()

function resolveTheme(id: unknown) {
  return themes.find(theme => theme.id === id) ?? themes[0]
}

function applyTheme(theme: Theme) {
  const root = document.documentElement
  root.dataset.theme = theme.id
  void loadThemeArtwork(theme.id)
  const style = getComputedStyle(root)
  const canvas = style.getPropertyValue('--canvas').trim()
  if (canvas) {
    document.querySelector('meta[name="theme-color"]')?.setAttribute('content', canvas)
    void syncWindowTheme(style.colorScheme, canvas)
  }
  subscribers.forEach(notify => notify())
}

function chooseTheme(id: string) {
  const theme = resolveTheme(id)
  writePreference(preferenceKey, theme.id)
  applyTheme(theme)
}

function subscribe(notify: () => void) {
  subscribers.add(notify)
  return () => { subscribers.delete(notify) }
}

function useTheme() {
  return useSyncExternalStore(subscribe, () => resolveTheme(document.documentElement.dataset.theme))
}

export function initializeTheme() {
  const restore = () => applyTheme(resolveTheme(readPreference(preferenceKey, '')))
  restore()
  window.addEventListener('storage', event => {
    if (event.key === preferenceKey || event.key === null) restore()
  })
}

function ThemePreview({ theme }: { theme: Theme }) {
  const { t } = useTranslation()
  useEffect(() => { void loadThemeArtwork(theme.id) }, [theme.id])
  return <>
    <span className="theme-preview" data-theme={theme.id} aria-hidden="true" />
    <span className="theme-caption">
      <strong>{t(theme.name)}</strong>
      <small>{t(theme.description)}</small>
    </span>
  </>
}

export function ThemePicker() {
  const { t } = useTranslation()
  const active = useTheme()
  return <div className="theme-grid" role="radiogroup" aria-label={t('Color theme')}>
    {themes.map(theme => <label key={theme.id} className="theme-card">
      <input type="radio" className="visually-hidden" name={preferenceKey} value={theme.id}
        checked={theme === active} onChange={() => chooseTheme(theme.id)} />
      <ThemePreview theme={theme} />
      {theme === active && <span className="theme-check" aria-hidden="true"><Check size={14} /></span>}
    </label>)}
  </div>
}

export default function ThemeSwitcher() {
  const { t } = useTranslation()
  const active = useTheme()
  return <div className="theme-switcher">
    <Select
      label={t('Color theme, currently {{theme}}', { theme: t(active.name) })}
      value={active.id}
      trigger={<><Palette size={18} aria-hidden="true" /><span>{t(active.name)}</span></>}
      options={themes.map(theme => ({ value: theme.id, label: <ThemePreview theme={theme} /> }))}
      onChange={chooseTheme}
    />
  </div>
}
