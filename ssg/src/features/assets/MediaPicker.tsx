import { Check, Plus, Upload, X } from 'lucide-react'
import { useState } from 'react'
import { AssetPreviewDialog, PreviewAction } from './AssetPreview'
import { AssetSearch, AssetStatus } from './AssetSearch'
import { useAssets, useAssetsByIds } from './queries'
import { kinds, type Asset, type Kind } from './types'
import { useTranslation } from '../../shared/i18n'
import { Thumb } from './Preview'
import { DialogAction, Empty, Modal } from '../../shared/ui'
import { Pager } from '../../shared/ui/Pager'

type Props = {
  label: string
  kind: Kind
  excludeIds?: readonly string[]
  limit?: number
  onSelect: (ids: string[]) => void
  onUpload: () => void
  close: () => void
}

const pageSize = 12

export default function MediaPicker({ label, kind, excludeIds, limit, onSelect, onUpload, close }: Props) {
  const { t } = useTranslation()
  const [query, setQuery] = useState('')
  const [offset, setOffset] = useState(0)
  const library = useAssets({ kind, q: query, offset, limit: pageSize, excludeIds })
  const assets = library.data?.items ?? []
  const [picked, setPicked] = useState<string[]>([])
  const chosen = useAssetsByIds(picked)
  // Page and search changes keep the order. A deletion in a different tab removes the item.
  const selection = chosen.isPending || chosen.error ? picked : chosen.data.map(item => item.id)
  const [preview, setPreview] = useState<Asset>()
  const atLimit = limit !== undefined && selection.length >= limit
  function toggle(id: string) {
    if (selection.includes(id)) setPicked(selection.filter(value => value !== id))
    else if (limit === 1) setPicked([id])
    else if (!atLimit) setPicked([...selection, id])
  }

  return (<>
    <Modal title={t('Select {{label}}', { label })} close={close}>
      <div className="modal-body media-picker">
        <AssetSearch value={query} onChange={value => { setQuery(value); setOffset(0) }} />
        <AssetStatus query={library} />
        {assets.length ? (
          <div className="picker-grid" key={offset}>
            {assets.map(asset => {
              const selected = selection.includes(asset.id)
              return (
                <div className="picker-item" key={asset.id}>
                  <button className="picker-select" type="button" aria-pressed={selected}
                    aria-label={t('{{name}} ({{kind}})', { name: asset.name, kind: t(kinds[kind]) })}
                    disabled={!selected && atLimit && limit !== 1} onClick={() => toggle(asset.id)}>
                    <div className="picker-cover"><Thumb asset={asset} /></div>
                    <span className="picker-caption" title={asset.name}>{asset.name}</span>
                    {selected && <Check size={18} aria-hidden="true" />}
                  </button>
                  <PreviewAction asset={asset} onClick={() => setPreview(asset)} />
                </div>
              )
            })}
          </div>
        ) : library.data && !offset && (
          query.trim() ? <p className="field-help">{t('No matching media found')}</p>
            : <Empty title={t('No available {{typeNames}} to add', { typeNames: t(kinds[kind]) })} action={
              <DialogAction icon={Upload} className="secondary" onClick={() => { close(); onUpload() }}>
                {t('Upload {{label}}', { label })}
              </DialogAction>
            } />
        )}
        {library.data && <Pager offset={offset} limit={pageSize} total={library.data.total} onChange={setOffset} />}
        <div className="actions wrap picker-actions">
          <DialogAction icon={X} className="secondary" onClick={close}>{t('Cancel')}</DialogAction>
          <DialogAction icon={Plus} className="primary" disabled={!selection.length} onClick={() => {
            onSelect(selection)
            close()
          }}>
            {selection.length ? t('Add {{selectionLength}} copies of media', { selectionLength: selection.length }) : t('Add Media')}
          </DialogAction>
        </div>
      </div>
    </Modal>
    {preview && <AssetPreviewDialog key={preview.id} asset={preview} close={() => setPreview(undefined)} />}
  </>)
}
