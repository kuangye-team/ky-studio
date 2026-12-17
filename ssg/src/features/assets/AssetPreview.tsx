import { Eye, Maximize, Minimize, Music2, Play } from 'lucide-react'
import { useState, type ComponentProps, type ReactNode } from 'react'
import { kinds, type Asset, type PreviewFile } from './types'
import { useTranslation } from '../../shared/i18n'
import { Preview, Thumb } from './Preview'
import { ImageZoom, ZoomControls, ZoomableImage } from './ImageZoom'
import { Modal } from '../../shared/ui'
import './asset-dialog.css'

function canExpand(asset: PreviewFile) {
  return asset.kind === 'image' || asset.kind === 'document'
}

export function PreviewAction({ asset, onClick }: { asset: Asset; onClick?: () => void }) {
  const { t } = useTranslation()
  const preview = canExpand(asset)
  const Icon = preview ? Eye : Play
  const content = <><Icon size={15} aria-hidden="true" />{t(preview ? 'Preview' : 'Play')}</>
  return onClick ? (
    <button type="button" className="preview-action" onClick={onClick} aria-haspopup="dialog"
      aria-label={t(preview ? 'Preview {{name}}' : 'Play {{name}}', { name: asset.name })}>{content}</button>
  ) : <span className="preview-action">{content}</span>
}

function PreviewButton({ asset, className, children }: { asset: PreviewFile; className: string; children: ReactNode }) {
  const { t } = useTranslation()
  const [open, setOpen] = useState(false)
  const label = t(canExpand(asset) ? 'Preview {{name}}' : 'Play {{name}}', { name: asset.name })
  return <>
    <button type="button" className={className} aria-label={label} aria-haspopup="dialog"
      onClick={() => setOpen(true)}>{children}</button>
    {open && <AssetPreviewDialog asset={asset} close={() => setOpen(false)} />}
  </>
}

export function SelectedAssetPreview({ asset }: { asset: Asset }) {
  return <PreviewButton asset={asset} className="selected-asset-preview">
    <Thumb asset={asset} />
    <PreviewAction asset={asset} />
  </PreviewButton>
}

export function OutputPreview(props: ComponentProps<typeof Preview>) {
  const media = <Preview {...props} />
  return props.asset.kind === 'image'
    ? <PreviewButton asset={props.asset} className="open-image-preview">{media}</PreviewButton>
    : media
}

export function AssetPreviewDialog({ asset, close, children }: { asset: PreviewFile; close: () => void; children?: ReactNode }) {
  const { t } = useTranslation()
  const [expanded, setExpanded] = useState(false)
  const [failed, setFailed] = useState(false)
  const isImage = asset.kind === 'image'
  const onError = () => setFailed(true)
  const dialog = (
    <Modal title={children ? t('{{kind}} preview', { kind: t(kinds[asset.kind]) }) : asset.name} close={close}
      className={['asset-dialog', !children && 'preview-only', expanded && 'expanded'].filter(Boolean).join(' ')}
      onEscape={expanded ? () => setExpanded(false) : close}
      headerAction={canExpand(asset) && <div className="preview-controls">
        {isImage && !failed && <ZoomControls />}
        <button type="button" className="icon-button"
          aria-label={t(expanded ? 'Exit full screen' : 'View full screen')} title={t(expanded ? 'Exit full screen' : 'View full screen')}
          onClick={() => setExpanded(value => !value)}>
          {expanded ? <Minimize size={19} /> : <Maximize size={19} />}
        </button>
      </div>}>
      <div className="asset-dialog-layout">
        <div className="asset-viewer" data-kind={asset.kind}>
          {asset.kind === 'audio' && <Music2 size={42} aria-hidden="true" />}
          {failed ? <p className="preview-error" role="status">{t('This file cannot be previewed.')}</p>
            : isImage ? <ZoomableImage asset={asset} onError={onError} />
            : <Preview asset={asset} autoPlay onError={onError} />}
        </div>
        {children}
      </div>
    </Modal>
  )
  return isImage ? <ImageZoom key={asset.url}>{dialog}</ImageZoom> : dialog
}
