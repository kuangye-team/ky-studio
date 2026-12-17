import { ArrowUpCircle, ArrowRight, X } from 'lucide-react'
import { useState } from 'react'
import { useTranslation } from '../../shared/i18n'
import type { Updates } from './updates'

export function UpdateNotice({ updates, view }: { updates: Updates; view: () => void }) {
  const { t } = useTranslation()
  const [dismissed, dismiss] = useState<string>()
  const { available: version, notificationId } = updates
  if (!notificationId || dismissed === notificationId) return null
  return <div className="workspace-update">
    <ArrowUpCircle size={17} aria-hidden="true" />
    <span role="status">{(updates.desktop || updates.downloadOnly) && version ? t('Skiff v{{version}} is available.', { version }) : t('A new workspace version is ready.')}</span>
    <button className="text-button" onClick={view}>{t('View update')}<ArrowRight size={14} /></button>
    <button className="icon-button" onClick={() => dismiss(notificationId)} aria-label={t('Dismiss message')}><X size={16} /></button>
  </div>
}
