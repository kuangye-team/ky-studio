import { useState } from 'react'
import { FileText, Music2, Film } from 'lucide-react'
import { useTranslation } from '../../shared/i18n'
import type { Asset, PreviewFile } from './types'
import DocumentPreview from './DocumentPreview'

function poster(id: string) {
  return '/api/assets/' + encodeURIComponent(id) + '/poster'
}

export function Thumb({ asset }: { asset: Asset }) {
  const [failedPoster, setFailedPoster] = useState('')
  if (asset.kind === 'image') return <img src={failedPoster === asset.id ? asset.url : poster(asset.id)}
    alt={asset.name} loading="lazy" decoding="async" onError={() => setFailedPoster(asset.id)} />
  if (asset.kind === 'document') return <div className="media-thumb document" aria-hidden="true">
    <FileText />{asset.name.split('.').pop()?.toUpperCase()}
  </div>
  if (asset.kind === 'video' && failedPoster !== asset.id)
    return <img src={poster(asset.id)} alt={asset.name} loading="lazy" decoding="async" onError={() => setFailedPoster(asset.id)} />
  return (
    <div className={'media-thumb ' + asset.kind}>
      {asset.kind === 'audio' ? <Music2 /> : <Film />}
    </div>
  )
}

export function Preview({ asset, autoPlay, onError, onDimensions }: {
  asset: PreviewFile
  autoPlay?: boolean
  onError?: () => void
  onDimensions?: (width: number, height: number) => void
}) {
  const { t } = useTranslation()
  if (asset.kind === 'document') return <DocumentPreview asset={asset} />
  if (asset.kind === 'image')
    return <img className="preview-image" src={asset.url} alt={asset.name} onError={onError}
      onLoad={e => onDimensions?.(e.currentTarget.naturalWidth, e.currentTarget.naturalHeight)} />
  if (asset.kind === 'audio') return <audio className="preview-player" aria-label={t('Preview {{name}}', { name: asset.name })}
    src={asset.url} controls autoPlay={autoPlay} onError={onError} preload="metadata" />
  return <video className="preview-image" src={asset.url} poster={asset.id ? poster(asset.id) : undefined} aria-label={asset.name}
    controls playsInline autoPlay={autoPlay} onError={onError} preload="metadata"
    onLoadedMetadata={e => onDimensions?.(e.currentTarget.videoWidth, e.currentTarget.videoHeight)} />
}
