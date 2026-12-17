import { useAssets, useUploadAsset } from './queries'
import { localizeMessage, useTranslation } from '../../shared/i18n'
import { usePreference, usePreferenceKey } from '../../shared/preferences'
import { FolderOpen, Upload } from 'lucide-react'
import { useRef, useState } from 'react'
import { formatSize } from '../../shared/utils/format'
import { kinds, type Asset } from './types'
import { message } from '../../shared/api/client'
import { Thumb } from './Preview'
import { Empty, Select } from '../../shared/ui'
import { Pager } from '../../shared/ui/Pager'
import { PreviewAction } from './AssetPreview'
import { AssetSearch, AssetStatus } from './AssetSearch'

const limit = 30

export function Library({
  select,
  notify,
}: {
  select: (a: Asset) => void
  notify: (s: string) => void
}) {
  const { t } = useTranslation()
  const [kind, setKind] = usePreference<Asset['kind'] | 'all'>(usePreferenceKey('library', 'kind'), 'all')
  const upload = useUploadAsset()
  const [origin, setOrigin] = usePreference<Asset['origin'] | 'all'>(usePreferenceKey('library', 'origin'), 'all')
  const [query, setQuery] = useState('')
  const [busy, setBusy] = useState(false)
  const file = useRef<HTMLInputElement>(null)
  const tools = useRef<HTMLDivElement>(null)
  const [offset, setOffset] = useState(0)
  const library = useAssets({ kind, origin, q: query, offset, limit })
  const visible = library.data?.items ?? []
  const filtered = !!query.trim() || kind !== 'all' || origin !== 'all'
  function changePage(next: number) {
    setOffset(next)
    tools.current?.scrollIntoView({ block: 'start' })
  }
  async function addFiles(files: File[]) {
    if (busy || !files.length) return
    setBusy(true)
    let count = 0
    const failures: string[] = []
    for (const item of files) {
      try {
        await upload(item)
        count++
      } catch (e) {
        failures.push(item.name + ': ' + localizeMessage(message(e), t))
      }
    }
    notify(
      [count ? t('Added ') + count + t(' media files.') : '', failures.join(' ')].filter(Boolean).join(' '),
    )
    if (count && offset) changePage(0)
    setBusy(false)
    if (file.current) file.current.value = ''
  }
  return (
    <div
      className="page"
      onDragOver={(e) => e.preventDefault()}
      onDrop={(e) => {
        e.preventDefault()
        void addFiles(Array.from(e.dataTransfer.files))
      }}
    >
      <input
        ref={file}
        type="file"
        multiple
        hidden
        accept="image/*,audio/*,video/*,.txt,.md,.docx"
        onChange={(e) => void addFiles(Array.from(e.target.files || []))}
      />
      <div className="library-tools" ref={tools}>
        <div className="filter-tabs" aria-label={t('Media type')}>
          {[['all', t('All')], ...Object.entries(kinds)].map(([id, label]) => (
            <button
              aria-pressed={kind === id}
              className={kind === id ? 'active' : ''}
              key={id}
              onClick={() => { setKind(id as typeof kind); setOffset(0) }}
            >
              {t(label)}
            </button>
          ))}
        </div>
        <div className="tool-filters">
          <AssetSearch value={query} onChange={value => { setQuery(value); setOffset(0) }} />
          <Select
            label={t('Media source')}
            value={origin}
            onChange={value => { setOrigin(value as typeof origin); setOffset(0) }}
            options={[
              { value: 'all', label: t('All sources') },
              { value: 'input', label: t('Upload media') },
              { value: 'generated', label: t('Generated files') },
            ]}
          />
          <button className="primary" disabled={busy} onClick={() => file.current?.click()}>
            <Upload size={16} />
            {busy ? t('Uploading…') : t('Upload media')}
          </button>
        </div>
      </div>
      <AssetStatus query={library} />
      {visible.length ? (
        <div className="library-grid">
          {visible.map((a) => (
            <button type="button" className="asset-item" aria-haspopup="dialog" onClick={() => select(a)} key={a.id}>
              <div className="asset-cover">
                <Thumb asset={a} />
                <span className="asset-kind">{t(kinds[a.kind])}</span>
                <PreviewAction asset={a} />
              </div>
              <div className="asset-info">
                <strong>{a.name}</strong>
                <small>
                  {a.origin === 'input' ? t('Upload media') : t('Generated files')} <i>·</i> {formatSize(a.size)}
                </small>
              </div>
            </button>
          ))}
        </div>
      ) : library.data && !offset && (
        <Empty
          title={filtered ? t('No matching media found') : t('Media library is empty')}
          detail={
            filtered
              ? t('Try other keywords or filters.')
              : t('Upload or drop images, audio, videos, or documents (TXT, MD, DOCX) here.')
          }
          icon={<FolderOpen size={29} />}
          action={
            !filtered && (
              <button className="secondary" disabled={busy} onClick={() => file.current?.click()}>
                <Upload size={15} />
                {t('Select file')}
              </button>
            )
          }
        />
      )}
      {library.data && <Pager offset={offset} limit={limit} total={library.data.total} onChange={changePage} />}
    </div>
  )
}
