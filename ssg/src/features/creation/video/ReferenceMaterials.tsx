import { useUploadAsset } from '../../assets/queries'
import { localizeMessage, useTranslation } from '../../../shared/i18n'
import { ArrowLeft, ArrowRight, FolderOpen, Upload, X } from 'lucide-react'
import { useId, useRef, useState } from 'react'
import { kinds, type Asset, type Kind } from '../../assets/types'
import { message } from '../../../shared/api/client'
import { SelectedAssetPreview } from '../../assets/AssetPreview'
import MediaPicker from '../../assets/MediaPicker'
import './reference-materials.css'

type Props = {
  ids: string[]
  assets: Asset[]
  allowedKinds: Kind[]
  description: string
  busy: boolean
  onChange: (ids: string[]) => void
  onUploading: (busy: boolean) => void
  notify: (message: string) => void
}

const referenceLabels: Record<Kind, string> = {
  image: '<Picture {{number}}>', video: '<Video {{number}}>', audio: '<Audio {{number}}>',
}
// Uploads are classified by extension on the server, including files dragged
// from apps that leave the browser's MIME type empty.
const extensions: Record<Kind, string[]> = {
  image: ['png', 'jpg', 'jpeg', 'webp', 'gif', 'avif', 'bmp', 'tiff', 'tif'],
  video: ['mp4', 'm4v', 'mov', 'webm', 'mkv', 'avi', 'mpeg', 'mpg'],
  audio: ['mp3', 'wav', 'flac', 'ogg', 'oga', 'opus', 'm4a', 'aac', 'aiff', 'weba'],
}

const groupLabels: Record<Kind, string> = { image: 'Images', audio: 'Audio clips', video: 'Videos' }
const uploadLabels: Record<Kind, string> = { image: 'Upload images', audio: 'Upload audio', video: 'Upload videos' }
const groupOrder: Kind[] = ['image', 'audio', 'video']

export default function ReferenceMaterials({ allowedKinds, description, ...props }: Props) {
  const { ids, assets, onChange, busy } = props
  const { t } = useTranslation()
  const labelId = useId()
  const byId = new Map(assets.map(asset => [asset.id, asset]))
  const chosen = ids.map((id, position) => ({ id, position, asset: byId.get(id) }))

  function move(from: number, to: number) {
    const next = [...ids]
    next[from] = ids[to]
    next[to] = ids[from]
    onChange(next)
  }

  return (
    <section className="field reference-materials" aria-labelledby={labelId}>
      <div className="field-line">
        <span className="field-label" id={labelId}>{t('Reference Media')}</span>
        {!!ids.length && <small>{t('Added {{count}} media files.', { count: ids.length })}</small>}
      </div>
      <small className="field-help">{description}</small>
      {[...groupOrder, undefined].map(kind => {
        const items = chosen.filter(item => item.asset?.kind === kind)
        const canAdd = kind && allowedKinds.includes(kind)
        if (!canAdd && !items.length) return null
        const heading = t(kind ? groupLabels[kind] : 'Unavailable media')
        return (
          <section className="reference-kind" aria-label={heading} key={kind ?? 'missing'}>
            <span className="field-label">{heading}</span>
            {items.length > 0 && (
              <ol className="reference-items" aria-label={t('Added Reference Media')}>
                {items.map(({ id, asset, position }, index) => {
                  const label = kind ? t(referenceLabels[kind], { number: index + 1 }) : t('Media')
                  return (
                    <li key={id + '-' + index}>
                      <div className="reference-cover">
                        {asset && <SelectedAssetPreview asset={asset} />}
                        <span className="reference-label">{label}</span>
                        <button type="button" disabled={busy} className="reference-remove"
                          aria-label={t('Remove {{label}}', { label })} onClick={() => onChange(ids.filter((_, at) => at !== position))}>
                          <X size={14} />
                        </button>
                      </div>
                      <div className="reference-caption">
                        <small title={asset?.name}>{asset?.name || t('Media details are unavailable')}</small>
                        {items.length > 1 && (
                          <div className="reference-order">
                            <button type="button" disabled={busy || index === 0} aria-label={t('Move {{label}} earlier', { label })} onClick={() => move(position, items[index - 1].position)}>
                              <ArrowLeft size={13} />
                            </button>
                            <button type="button" disabled={busy || index === items.length - 1} aria-label={t('Move {{label}} later', { label })} onClick={() => move(position, items[index + 1].position)}>
                              <ArrowRight size={13} />
                            </button>
                          </div>
                        )}
                      </div>
                    </li>
                  )
                })}
              </ol>
            )}
            {canAdd && <ReferenceUpload {...props} kind={kind} />}
          </section>
        )
      })}
    </section>
  )
}

type UploadProps = Omit<Props, 'allowedKinds' | 'description'> & { kind: Kind }

function ReferenceUpload({ ids, kind, busy, onChange, onUploading, notify }: UploadProps) {
  const upload = useUploadAsset()
  const { t } = useTranslation()
  const fileInput = useRef<HTMLInputElement>(null)
  const uploading = useRef(false)
  const [uploadStatus, setUploadStatus] = useState('')
  const [picker, setPicker] = useState(false)
  const typeNames = t(kinds[kind])
  const title = t(uploadLabels[kind])

  async function addFiles(files: File[]) {
    if (!files.length || busy || uploading.current) return
    uploading.current = true
    onUploading(true)
    const next = [...ids]
    const errors: string[] = []
    try {
      for (const [index, file] of files.entries()) {
        const extension = file.name.match(/\.([^.]+)$/)?.[1].toLowerCase()
        if (!extension || !extensions[kind].includes(extension)) {
          errors.push(t('Could not add “{{name}}”. Choose a supported file: {{types}}.', { name: file.name, types: typeNames }))
          continue
        }
        setUploadStatus(t('Uploading {{value1}} / {{filesLength}}', { value1: index + 1, filesLength: files.length }))
        try {
          const asset = await upload(file)
          next.push(asset.id)
          onChange([...next])
        } catch (error) {
          errors.push(t('{{fileName}} upload failed, {{value2}}', { fileName: file.name, value2: localizeMessage(message(error), t) }))
        }
      }
      if (errors.length) notify(errors.join(' '))
    } finally {
      uploading.current = false
      setUploadStatus('')
      onUploading(false)
    }
  }

  return (
    <>
      <div className="upload-zone reference-upload"
        onDragOver={event => event.preventDefault()}
        onDrop={event => {
          event.preventDefault()
          void addFiles(Array.from(event.dataTransfer.files))
        }}>
        <div className="upload-buttons">
          <button className="small-button" type="button" disabled={busy} onClick={() => fileInput.current?.click()}>
            <Upload size={15} /> {title}
          </button>
          <button className="small-button" type="button" disabled={busy} onClick={() => setPicker(true)}>
            <FolderOpen size={15} /> {t('Choose {{label}} from the Media Library', { label: t(groupLabels[kind]) })}
          </button>
        </div>
        <small aria-live="polite" className={uploadStatus ? undefined : 'drop-hint'}>{uploadStatus || t('You can also drop {{typeNames}} here', { typeNames })}</small>
        <input type="file" multiple accept={kind + '/*'} hidden ref={fileInput} aria-label={title}
          onChange={event => {
            const files = Array.from(event.target.files || [])
            event.target.value = ''
            void addFiles(files)
          }} />
      </div>
      {picker && <MediaPicker label={t(groupLabels[kind])} kind={kind} excludeIds={ids}
        onSelect={selection => onChange([...ids, ...selection])} onUpload={() => fileInput.current?.click()} close={() => setPicker(false)} />}
    </>
  )
}
