import { useTranslation } from '../../shared/i18n'
import { Film, FolderOpen, ImagePlus, Music2, Upload, X } from 'lucide-react'
import { SelectedAssetPreview } from '../assets/AssetPreview'
import MediaPicker from '../assets/MediaPicker'
import { useId, useRef, useState } from 'react'
import { kinds, type Asset, type Kind } from '../assets/types'
import { Preview } from '../assets/Preview'

type Props = {
  label: string
  ids: string[]
  limit: number
  kind?: Kind
  firstNumber?: number
  roleSlot?: boolean
  optional?: boolean
  assets: Asset[]
  excludeIds?: string[]
  busy: boolean
  uploading: boolean
  onAdd: (id: string) => void
  onRemove: (id: string) => void
  onUpload: (files: File[]) => void
}

export default function MediaInputField({
  label, ids, limit, kind = 'image', firstNumber, roleSlot, optional, assets, excludeIds, busy, uploading, onAdd, onRemove, onUpload,
}: Props) {
  const { t } = useTranslation()
  const Icon = kind === 'video' ? Film : kind === 'audio' ? Music2 : ImagePlus
  const labelId = useId()
  const tag = firstNumber && `<${{ image: 'Picture', video: 'Video', audio: 'Audio' }[kind]} ${firstNumber}>`
  const input = useRef<HTMLInputElement>(null)
  const [picker, setPicker] = useState(false)
  const selected = roleSlot ? assets.find((asset) => asset.id === ids[0]) : undefined
  return (
    <section className={roleSlot ? 'field role-input' : 'field'} aria-labelledby={labelId}>
      <div className="field-line">
        <span className="field-label" id={labelId}>{label}</span>
        <small>{optional && t('Optional') + ' · '}{roleSlot ? tag || t(kinds[kind]) : t('Selected {{count}} / {{limit}}', { count: ids.length, limit })}</small>
      </div>
      {!!ids.length && (
        <div className="input-grid">
          {ids.map((id, index) => {
            const asset = assets.find((a) => a.id === id)
            return (
              <div className="input-thumb" key={id} title={asset?.name}>
                {asset && <SelectedAssetPreview asset={asset} />}
                <small>{roleSlot ? label : firstNumber === undefined ? asset?.name : `<Picture ${firstNumber + index}>`}</small>
                <button
                  type="button"
                  className="remove-input"
                  aria-label={t('Remove {{label}}', { label: asset?.name || label })}
                  onClick={() => onRemove(id)}
                >
                  <X size={12} />
                </button>
              </div>
            )
          })}
          {roleSlot && <div className="slot-media">
            <span className="slot-filename">{selected?.name}</span>
            {selected?.kind === 'audio' && <Preview asset={selected} />}
          </div>}
        </div>
      )}
      {ids.length < limit && (
        <div
          className="upload-zone"
          onDragOver={(event) => event.preventDefault()}
          onDrop={(event) => {
            event.preventDefault()
            if (!busy) onUpload(Array.from(event.dataTransfer.files))
          }}
        >
          <Icon size={22} />
          <div className="upload-buttons">
            <button type="button" className="small-button" aria-label={t('Upload {{label}}', { label })} onClick={() => input.current?.click()}>
              <Upload size={14} />{uploading ? t('Uploading…') : roleSlot ? t('Upload') : t('Upload {{label}}', { label })}
            </button>
            <button type="button" className="small-button" aria-label={roleSlot ? t('Choose {{label}} from the Media Library', { label }) : undefined} onClick={() => setPicker(true)}>
              <FolderOpen size={14} />{roleSlot ? t('Media Library') : t('Choose from Media Library')}
            </button>
          </div>
          <small className="drop-hint">{t('You can also drop a file here.')}</small>
        </div>
      )}
      <input
        type="file" accept={kind + '/*'} multiple={limit > 1} hidden ref={input}
        aria-label={t('Upload {{label}}', { label })}
        onChange={(event) => {
          const files = Array.from(event.target.files || [])
          event.target.value = ''
          onUpload(files)
        }}
      />
      {picker && <MediaPicker label={label} kind={kind} excludeIds={excludeIds} limit={limit - ids.length}
        onSelect={selection => selection.forEach(id => onAdd(id))} onUpload={() => input.current?.click()} close={() => setPicker(false)} />}
    </section>
  )
}
