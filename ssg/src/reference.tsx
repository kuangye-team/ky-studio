import { createRoot } from 'react-dom/client'
import { ApiReferenceReact } from '@scalar/api-reference-react'
import '@scalar/api-reference-react/style.css'
import { i18n } from './shared/i18n'

const container = document.getElementById('reference')
const root = container && createRoot(container)
const workspace = window.frameElement?.ownerDocument.documentElement

function render() {
  const locale = workspace?.lang || i18n.language
  const scheme = workspace && getComputedStyle(workspace).colorScheme
  document.documentElement.lang = locale
  document.title = i18n.t('Skiff · API Reference', { lng: locale })
  root?.render(
    <ApiReferenceReact
      key={`${locale}-${scheme}`}
      configuration={{
        url: `/api/v1/openapi.json?lang=${encodeURIComponent(locale)}`,
        persistAuth: false,
        agent: { disabled: true },
        withDefaultFonts: false,
        hideClientButton: true,
        hideTestRequestButton: !!workspace,
        showDeveloperTools: 'never',
        localization: { locale },
        forceDarkModeState: scheme === 'dark' || scheme === 'light' ? scheme : undefined,
      }}
    />,
  )
}

if (root) {
  render()
  i18n.on('languageChanged', render)
  if (workspace) {
    const observer = new MutationObserver(render)
    observer.observe(workspace, { attributeFilter: ['data-theme', 'lang'] })
    window.addEventListener('pagehide', () => observer.disconnect(), { once: true })
  }
}
