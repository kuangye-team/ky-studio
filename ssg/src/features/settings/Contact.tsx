import { ArrowUpRight, Check, Copy, Github, Mail } from 'lucide-react'
import { useRef, useState } from 'react'
import { useTranslation } from '../../shared/i18n'

const contactEmail = 'contact@kuangye.team'
const repository = 'kuangye-team/ky-studio'
const projectUrl = 'https://github.com/' + repository
export const releasesUrl = projectUrl + '/releases'

export function ContactEmail() {
  const { t } = useTranslation()
  const address = useRef<HTMLSpanElement>(null)
  const [status, setStatus] = useState('')
  async function copy() {
    try {
      await navigator.clipboard.writeText(contactEmail)
      setStatus('Copied')
    } catch {
      if (address.current) window.getSelection()?.selectAllChildren(address.current)
      setStatus('Select the email address to copy it.')
    }
  }
  return <>
    <button type="button" className="about-row" onClick={copy} aria-label={t('Copy email address') + ' ' + contactEmail}>
      <Mail size={17} />{t('Email')}<span ref={address}>{contactEmail}</span>
      {status === 'Copied' ? <Check size={16} /> : <Copy size={16} />}
    </button>
    <span role="status" className="contact-status">{t(status)}</span>
  </>
}

export function Contact() {
  const { t } = useTranslation()
  return <section className="about-contact">
    <h3>{t('Get in touch')}</h3>
    <a className="about-row" href={projectUrl} target="_blank" rel="noopener noreferrer">
      <Github size={17} />{t('Project')}<span>{repository}</span><ArrowUpRight size={17} />
    </a>
    <ContactEmail />
  </section>
}
