import { AlertTriangle, ArrowRightLeft, Check, ChevronDown, ChevronRight, CircleHelp, ExternalLink, ShieldCheck, ShieldAlert, X } from 'lucide-react'
import { useState } from 'react'
import { createPortal } from 'react-dom'
import { useTranslation, type Translate } from '../../shared/i18n'
import { DialogAction, Modal } from '../../shared/ui'
import type { LicenseInfo, LicensePolicy } from './terms'
import './license-notice.css'

const badges = {
  allowed: { label: 'Commercial use allowed', icon: ShieldCheck },
  conditional: { label: 'Conditional use', icon: AlertTriangle },
  restricted: { label: 'Restricted use', icon: ShieldAlert },
  unknown: { label: 'License unverified', icon: CircleHelp },
}

type Props = {
  license: LicenseInfo
  onSwitch?: () => void
  unverified?: boolean
}
type ReviewProps = Props & { onClose: () => void; onAccept?: () => void; fileOnly?: boolean }

function modelName(license: LicenseInfo, t: Translate) {
  return [license.model_name, license.model_parameters].filter(Boolean).map(name => t(name)).join(' · ')
}

function Badge({ status }: { status: LicenseInfo['status'] }) {
  const { t } = useTranslation()
  const { icon: Icon, label } = badges[status]
  return <span className="license-badge" data-status={status}>
    <Icon size={14} aria-hidden="true" />{t(label)}
  </span>
}

function excludedRegions(regions: string[], locale: string) {
  const labels = new Intl.DisplayNames(locale, { type: 'region' })
  return new Intl.ListFormat(locale).format(regions.map(r => labels.of(r) ?? r))
}

function PolicyDetails({ policy, license, expanded }: { policy: LicensePolicy; license: LicenseInfo; expanded: boolean }) {
  const { t, locale } = useTranslation()
  const files = license.components.filter(file => file.policy_ids.includes(policy.id))
  return <details className="license-policy" open={expanded}>
    <summary>
      <ChevronDown size={15} aria-hidden="true" />
      <strong>{t(policy.name)}</strong>
      <Badge status={policy.status} />
    </summary>
    <dl>
      <dt>{t('Using the model')}</dt><dd>{t(policy.model)}</dd>
      <dt>{t('Using your work')}</dt><dd>{t(policy.output)}</dd>
      {!!policy.regions?.length && <>
        <dt>{t('Regions excluded')}</dt>
        <dd>{excludedRegions(policy.regions, locale)}</dd>
      </>}
      {policy.disclosure && <><dt>{t('When sharing')}</dt><dd>{t(policy.disclosure)}</dd></>}
      <dt>{t('Offering a service')}</dt><dd>{t(policy.hosting)}</dd>
      {policy.attribution && <><dt>{t('Required credit')}</dt><dd>{policy.attribution}</dd></>}
    </dl>
    <div className="license-sources">
      {policy.url && <a className="text-button" href={policy.url} target="_blank" rel="noreferrer">
        {t('Original terms')}<ExternalLink size={13} aria-hidden="true" />
      </a>}
      <span>{policy.version !== policy.reviewed && policy.version !== policy.name && policy.version + ' · '}
        {t('Reviewed {{date}}', { date: policy.reviewed })}</span>
    </div>
    {files.length > 0 && <details className="license-files">
      <summary>{t('Model files covered ({{count}})', { count: files.length })}</summary>
      <ul>{files.map((file, i) => <li key={i}>{file.name}</li>)}</ul>
    </details>}
  </details>
}

const customMessage = 'For uploads or custom links, check the license with the file provider. The terms below apply to the recommended file.'

export function LicenseReview({ license, onAccept, onClose, onSwitch, unverified, fileOnly }: ReviewProps) {
  const { t } = useTranslation()
  const title = onAccept ? 'Before you generate' : fileOnly ? 'File license' : 'Model license'
  return createPortal(
    <Modal title={t(title)} className="license-dialog" close={onClose}>
      <div className="modal-body license-body">
        <div className="license-title">
          <strong>{fileOnly ? license.components[0]?.name : modelName(license, t)}</strong>
          {unverified && <Badge status="unknown" />}
        </div>
        {unverified && <p className="license-caution">{t(customMessage)}</p>}
        {!fileOnly && license.policies.length > 1 && <p className="license-combination">
          {t('All of the following terms apply to this selection.')}
        </p>}
        {license.policies.map((policy, i) => <PolicyDetails key={policy.id} policy={policy} license={license}
          expanded={i === 0 || policy.status !== 'allowed'} />)}
        <p className="license-note">{fileOnly
          ? t('Other files used with this model may have different terms.')
          : t('Check that you have permission to use any images, voices or music you include.')}</p>
      </div>
      {(onAccept || onSwitch) && <footer className="license-actions">
        {onAccept && <p>{t('Continuing confirms you have read the terms. You may still need separate permission.')}</p>}
        <div>
          {onSwitch && <DialogAction className="secondary" icon={ArrowRightLeft} onClick={() => { onClose(); onSwitch() }}>
            {t('Switch to FLUX.2 Klein 4B')}
          </DialogAction>}
          {onAccept && <DialogAction className="text-button" icon={X} onClick={onClose}>{t('Cancel')}</DialogAction>}
          {onAccept && <DialogAction className="primary" icon={Check} onClick={onAccept}>{t('Continue and generate')}</DialogAction>}
        </div>
      </footer>}
    </Modal>,
    document.body,
  )
}

function WorkTerms({ policies }: { policies: LicensePolicy[] }) {
  const { t, locale } = useTranslation()
  const restrictions = policies.filter(p => p.status !== 'allowed')
  const exclusions = [...new Set(policies.flatMap(p => p.regions ?? []))]
  const notes = [...new Set(restrictions.flatMap(p => p.disclosure ? [p.output, p.disclosure] : [p.output]))]
  return <>
    {exclusions.length > 0 && <span>{t('Regions excluded')} · {excludedRegions(exclusions, locale)}</span>}
    {notes.map(note => <span key={note}>{t(note)}</span>)}
  </>
}

export function LicenseNotice({ license, variant, onSwitch, unverified }: Props & {
  variant: 'model' | 'footer' | 'file' | 'output'
}) {
  const { t } = useTranslation()
  const [open, setOpen] = useState(false)
  if (variant === 'footer' && license.status === 'allowed') return null
  const { policies } = license
  const status = unverified ? 'unknown' : license.status
  const primary = policies.find(p => p.status === 'restricted' || p.status === 'conditional') ?? policies[0]
  const unknown = policies.some(p => p.status === 'unknown')
  const credits = [...new Set(policies.map(p => p.attribution).filter(Boolean))]
  return <>
    <button type="button" className={'license-notice license-' + variant} data-status={status}
      aria-haspopup="dialog" onClick={() => setOpen(true)}>
      {variant === 'model' ? <Badge status={status} /> : <>
        <span className="license-copy">
          {variant === 'footer' && <>
            {credits.length > 0 && <strong>{credits.join(' · ')}</strong>}
            <span>{t(primary.summary)} {unknown && primary.status !== 'unknown' && t('Some files have unverified licenses.')}</span>
          </>}
          {variant === 'output' && <>
            <strong>{t('Usage and sharing')} · {modelName(license, t)}</strong>
            <WorkTerms policies={policies} />
          </>}
          {variant === 'file' && <>
            <strong>{t(badges[status].label)}</strong>
            {unverified ? <span>{t('Check the license with the provider of this file.')}</span> : <span>{t(primary.summary)}</span>}
          </>}
        </span>
        <span className="license-link">{t('View license')}<ChevronRight size={14} aria-hidden="true" /></span>
      </>}
    </button>
    {open && <LicenseReview license={license} onSwitch={onSwitch} fileOnly={variant === 'file'}
      unverified={unverified} onClose={() => setOpen(false)} />}
  </>
}
