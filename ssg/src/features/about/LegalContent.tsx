import { ArrowUpRight, ChevronDown, Search } from 'lucide-react'
import { useEffect, useState } from 'react'
import { useTranslation } from '../../shared/i18n'
import { ContactEmail } from '../settings/Contact'
import './legal.css'

type Notice = { name: string; version?: string; identifier?: string; text?: string; url: string }
type Catalog = { project: Notice[]; workflows: Notice[]; web: Notice[] }

function validGroup(items: unknown): items is Notice[] {
  return Array.isArray(items) && items.length > 0 && items.every(item =>
    typeof item?.name === 'string' && typeof item.url === 'string' && item.url.startsWith('https://')
    && [item.version, item.identifier, item.text].every(field => field == null || typeof field === 'string'))
}

function Credits() {
  const { t } = useTranslation()
  const [catalog, setCatalog] = useState<Catalog>()
  const [failed, setFailed] = useState(false)
  const [attempt, retry] = useState(0)
  const [query, setQuery] = useState('')

  useEffect(() => {
    const controller = new AbortController()
    setFailed(false)
    fetch('/licenses.json', { signal: controller.signal })
      .then(async response => {
        if (!response.ok) throw new Error('Could not load license list.')
        const data = await response.json()
        if (!validGroup(data?.project) || !validGroup(data.workflows) || !validGroup(data.web)) {
          throw new Error('Invalid license list.')
        }
        if (!controller.signal.aborted) setCatalog(data)
      })
      .catch(() => { if (!controller.signal.aborted) setFailed(true) })
    return () => controller.abort()
  }, [attempt])

  if (failed) return <div className="legal-content" role="alert">
    <p>{t('Could not load the licenses.')}</p>
    <button className="secondary" onClick={() => retry(n => n + 1)}>{t('Retry')}</button>
  </div>
  if (!catalog) return <p role="status">{t('Loading licenses…')}</p>

  const search = query.trim().toLowerCase()
  const groups = [
    { title: 'Software license', entries: catalog.project },
    { title: 'Workflows & examples', entries: catalog.workflows },
    { title: 'Web components', entries: catalog.web },
  ].map(({ title, entries }) => ({
    title, items: entries.filter(item => [item.name, item.version, item.identifier].join(' ').toLowerCase().includes(search)),
  }))
  return <div className="legal-content">
    <p>{t('Skiff is licensed under the GNU GPL version 3 only. Each model has separate terms that may also apply to your work.')}</p>
    <label className="notice-search">
      <Search size={17} aria-hidden="true" />
      <input type="search" value={query} onChange={event => setQuery(event.target.value)}
        aria-label={t('Search components or licenses')} placeholder={t('Search components or licenses')} />
    </label>
    {groups.every(group => !group.items.length) && <p role="status">{t('No matching items')}</p>}
    {groups.map(({ title, items }) => items.length > 0 && <section key={title} className="notice-list">
      <h3>{t(title)}{items.length > 1 && ` · ${items.length}`}</h3>
      {items.map(item => <details key={item.name + '@' + item.version}>
        <summary>
          <span>{item.name}{item.version && <small> {item.version}</small>}</span>
          <small>{item.identifier}</small>
          <ChevronDown size={15} aria-hidden="true" />
        </summary>
        <a className="text-button" href={item.url} target="_blank" rel="noopener noreferrer">
          {t('View source project')}<ArrowUpRight size={15} aria-hidden="true" />
        </a>
        {item.text ? <pre>{item.text}</pre> : <p>{t('See the project page for the license text.')}</p>}
      </details>)}
    </section>)}
  </div>
}

const topics = [
  ['Where is my work stored?',
    'The computer or server running your workspace stores your account, media, job history and connections. This device remembers your language, appearance, prompt drafts and creation settings, even after you sign out.'],
  ['Where do my files go?',
    'When you generate, Skiff sends your prompt and input files to the selected ComfyUI instance. If you choose a remote instance, that server receives the files, including any photos or voice recordings you use.'],
  ['What happens when I delete a file?',
    'Deleting a file from the Media Library can leave copies in the input and output folders on the instance. Check those folders separately. For help removing data from a shared server, contact its administrator.'],
  ['Who can access my workspace?',
    'Your sign-in cookie lasts up to seven days. Tools you give an access token can read or change content according to its permissions. You can revoke tokens in Developer Center.'],
  ['When does Skiff go online?',
    'Installing tools and downloading models connect to download providers. The desktop app may check for updates at startup. When you use the web app, your workspace server checks for new releases online.'],
]

function Privacy() {
  const { t, locale } = useTranslation()
  const date = new Intl.DateTimeFormat(locale, { dateStyle: 'long', timeZone: 'UTC' }).format(new Date('2026-12-16'))
  return <article className="legal-content privacy-notice">
    <small>{t('Updated {{date}}', { date })}</small>
    {topics.map(([title, description]) => <section key={title}>
      <h3>{t(title)}</h3>
      <p>{t(description)}</p>
    </section>)}
    <section className="about-contact">
      <h3>{t('Get in touch')}</h3>
      <p>{t('For privacy questions, email the Skiff team. Please leave out passwords, access tokens and private files.')}</p>
      <ContactEmail />
    </section>
  </article>
}

export default function LegalContent({ page }: { page: 'licenses' | 'privacy' }) {
  return page === 'licenses' ? <Credits /> : <Privacy />
}
