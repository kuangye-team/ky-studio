import * as Tabs from '@radix-ui/react-tabs'
import { BookOpen, KeyRound } from 'lucide-react'
import { useRef, useState } from 'react'
import { useTranslation } from '../../shared/i18n'
import AccessTokens from './AccessTokens'
import './developer.css'

export default function DeveloperCenter() {
  const { t } = useTranslation()
  const [tab, setTab] = useState('tokens')
  const [visited, setVisited] = useState(false)
  const tokenTab = useRef<HTMLButtonElement>(null)

  return (
    <Tabs.Root className="developer" value={tab} onValueChange={value => {
      if (value === 'reference') setVisited(true)
      setTab(value)
    }}>
      <header className="dev-header">
        <h1>{t('Developer Center')}</h1>
        <Tabs.List className="filter-tabs" aria-label={t('Developer Center')}>
          <Tabs.Trigger value="tokens" ref={tokenTab}><KeyRound size={16} />{t('Access tokens')}</Tabs.Trigger>
          <Tabs.Trigger value="reference"><BookOpen size={16} />{t('API reference')}</Tabs.Trigger>
        </Tabs.List>
      </header>
      <Tabs.Content value="tokens">
        <AccessTokens />
      </Tabs.Content>
      <Tabs.Content value="reference" className="dev-reference" forceMount hidden={tab !== 'reference'}>
        {visited && (
          <iframe
            src="/reference.html"
            title={t('API reference')}
            onLoad={event => {
              // The API introduction links back to this workspace. Keep it out of the frame.
              event.currentTarget.contentDocument?.addEventListener('click', click => {
                if (!(click.target as Element).closest('a[href="/#/developer"]')) return
                click.preventDefault()
                setTab('tokens')
                tokenTab.current?.focus()
              })
            }}
          />
        )}
      </Tabs.Content>
    </Tabs.Root>
  )
}
