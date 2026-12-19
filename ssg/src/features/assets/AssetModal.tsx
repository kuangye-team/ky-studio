import { localizeMessage, useTranslation } from '../../shared/i18n'
import { Check, ChevronRight, Copy, Trash2, X } from 'lucide-react'
import { Fragment, useState } from 'react'
import { useDeleteAsset } from './queries'
import { message } from '../../shared/api/client'
import { DialogAction } from '../../shared/ui'
import { formatDate, formatSize } from '../../shared/utils/format'
import type { Asset } from './types'
import { assetActions } from './assetActions'
import type { Draft } from '../creation/useCreation'
import { AssetPreviewDialog } from './AssetPreview'
import { AssetDownload } from './AssetDownload'
import { LicenseNotice } from '../licenses/LicenseNotice'

export function AssetModal({
  asset,
  close,
  removed,
  create,
}: {
  asset: Asset
  close: () => void
  removed: () => void
  create: (draft: Draft) => void
}) {
  const deleteAsset = useDeleteAsset()
  const { t, locale } = useTranslation()
  const [confirm, setConfirm] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [copied, setCopied] = useState(false)
  const actions = assetActions[asset.kind]
  async function remove() {
    if (!confirm) {
      setConfirm(true)
      return
    }
    setBusy(true)
    try {
      await deleteAsset(asset.id)
      removed()
      close()
    } catch (e) {
      setError(message(e))
      setBusy(false)
    }
  }
  return (
    <AssetPreviewDialog asset={asset} close={close}>
      <div className="asset-details">
        <div className="asset-file">
          <h3>{asset.name.split(/(?<=[_-])/).map((part, index) =>
            <Fragment key={index}>{index > 0 && <wbr />}{part}</Fragment>
          )}</h3>
          <div className="asset-file-meta">
            <span>{formatSize(asset.size)}</span>
            <time dateTime={asset.created_at}>{formatDate(asset.created_at, locale)}</time>
          </div>
        </div>
        {asset.license && <LicenseNotice variant="output" license={asset.license} />}
        {actions.length > 0 && (
          <section className="asset-creation">
            <h3>{t('Create with this file')}</h3>
            <div className="asset-creation-actions">
              {actions.map(({ label, mode, role, operation }, index) => (
                <button
                  key={operation}
                  className={index === 0 ? 'primary' : 'secondary'}
                  onClick={() => create({ mode, operation, inputs: [{ role, asset_id: asset.id }] })}
                >
                  {t(label)}<ChevronRight size={15} aria-hidden="true" />
                </button>
              ))}
            </div>
          </section>
        )}
        <div className="asset-file-actions">
          {!confirm && <DialogAction icon={copied ? Check : Copy} className="text-button" onClick={async () => {
            try { await navigator.clipboard.writeText(asset.id); setCopied(true) }
            catch { setError(t('Copy failed. Media ID: {{id}}',{id:asset.id})) }
          }}>{t(copied ? 'Copied' : 'Copy media ID')}</DialogAction>}
          {confirm && <p className="asset-delete-note" role="status">{t('After deletion, the media file will be removed from the workspace.')}</p>}
          {confirm ? <DialogAction icon={X} className="text-button" onClick={() => { setConfirm(false); setError('') }} disabled={busy}>
            {t('Cancel')}
          </DialogAction> : <AssetDownload asset={asset} />}
          <DialogAction icon={Trash2} className="text-button asset-delete" onClick={remove} busy={busy}>
            {confirm ? t('Confirm media deletion') : t('Delete')}
          </DialogAction>
        </div>
        {error && (
          <p role="alert" className="inline-message bad">{localizeMessage(error, t)}</p>
        )}
      </div>
    </AssetPreviewDialog>
  )
}
