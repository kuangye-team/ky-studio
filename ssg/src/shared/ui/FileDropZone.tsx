import { useTranslation } from '../i18n'
import { useRef, useState, type DragEvent, type ReactNode } from 'react'
import { Upload } from 'lucide-react'
import './model-drop-zone.css'

function isFileDrag(event: DragEvent) {
  return event.dataTransfer.types.includes('Files')
}

function droppedFiles(transfer: DataTransfer) {
  const items = Array.from(transfer.items).filter((item) => item.kind === 'file')
  if (!items.length) return Array.from(transfer.files)
  return items
    .filter((item) => !item.webkitGetAsEntry?.()?.isDirectory)
    .map((item) => item.getAsFile())
    .filter((file): file is File => file !== null)
}

export default function FileDropZone({
  label,
  enabled,
  onFiles,
  children,
}: {
  label: string
  enabled: boolean
  onFiles: (files: File[], folder?: string) => void
  children: ReactNode
}) {
  const { t } = useTranslation()
  const depth = useRef(0)
  const [hovering, setHovering] = useState(false)
  const active = enabled && hovering

  return (
    <div
      role="region"
      aria-label={label}
      className={'model-drop-zone' + (active ? ' is-dragging' : '')}
      onDragEnter={(event) => {
        if (!isFileDrag(event)) return
        event.preventDefault()
        depth.current++
        setHovering(true)
      }}
      onDragOver={(event) => {
        if (!isFileDrag(event)) return
        event.preventDefault()
        event.dataTransfer.dropEffect = enabled ? 'copy' : 'none'
      }}
      onDragLeave={() => {
        depth.current = Math.max(0, depth.current - 1)
        if (depth.current === 0) setHovering(false)
      }}
      onDrop={(event) => {
        if (!isFileDrag(event)) return
        event.preventDefault()
        depth.current = 0
        setHovering(false)
        if (!enabled) return
        const files = droppedFiles(event.dataTransfer)
        if (files.length) {
          const target = event.target instanceof Element ? event.target : null
          const folder = target?.closest<HTMLElement>('[data-model-folder]')?.dataset.modelFolder
          onFiles(files, folder)
        }
      }}
    >
      {children}
      {active && <div className="model-drop-hint"><Upload size={15} />{t('Release to select upload location')}</div>}
    </div>
  )
}
