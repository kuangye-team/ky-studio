import { useQuery, useQueryClient } from '@tanstack/react-query'
import { queryError, resource } from '../../../shared/api/query'
import { localizeMessage, useTranslation } from '../../../shared/i18n'
import { Fragment, useEffect, useLayoutEffect, useRef, useState } from 'react'
import { Pager } from '../../../shared/ui/Pager'
import {
  ArrowLeft,
  Download,
  Film,
  FileText,
  Music2,
  Image,
  ChevronRight,
  FileBox,
  Folder,
  FolderOpen,
  LayoutGrid,
  Link2,
  List,
  Pencil,
  RefreshCw,
  Search,
  Trash2,
  Upload,
} from 'lucide-react'
import type { PreviewFile } from '../../assets/types'
import { AssetPreviewDialog } from '../../assets/AssetPreview'
import InstanceFileForm from './InstanceFileForm'
import { fileName, modelSize } from '../../../shared/utils/format'
import type { InstanceFile, FileAction, FileListing, Feature } from './types'
import FileDropZone from '../../../shared/ui/FileDropZone'
import './instance-models.css'

type View = 'list' | 'tiles'
type Entry =
  | { kind: 'folder'; path: string }
  | { kind: 'file'; path: string; file: InstanceFile }

const pageSize = 100
const parentPath = (path: string) => path.slice(0, Math.max(0, path.lastIndexOf('/')))

function FileEntries({
  mediaUrl,
  preview,
  entries,
  view,
  searching,
  features,
  reading,
  openFolder,
  manage,
}: {
  mediaUrl?: string
  preview: (asset: PreviewFile) => void
  entries: Entry[]
  view: View
  searching: boolean
  features: Feature[]
  reading: boolean
  openFolder: (path: string) => void
  manage: (action: FileAction) => void
}) {
  const { t, locale } = useTranslation()
  const canRename = features.includes('rename')
  const canDelete = features.includes('delete')
  const showActions = (mediaUrl || canRename || canDelete) && entries.some((entry) => entry.kind === 'file')
  const rows = entries.map((entry) => {
    const { path } = entry
    const name = fileName(path)
    if (entry.kind === 'folder') {
      const folder = (
        <button className="model-folder-entry" title={path} onClick={() => openFolder(path)}>
          <span className="model-entry-icon folder">
            <Folder size={19} />
          </span>
          <span className="model-entry-text">
            <strong>{name}</strong>
          </span>
          <ChevronRight className="folder-arrow" size={14} />
        </button>
      )
      return view === 'list' ? (
        <tr key={'folder/' + path} data-model-folder={path}>
          <td>{folder}</td>
          <td className="model-size">—</td>
          {showActions && <td />}
        </tr>
      ) : (
        <li key={'folder/' + path} data-model-folder={path}>
          {folder}
        </li>
      )
    }

    const { file } = entry
    const key = (file.path_index ?? 0) + '/' + path
    const url = mediaUrl ? mediaUrl + '&path=' + encodeURIComponent(path) : ''
    const asset = mediaUrl && file.kind && file.kind !== 'file' && file.mime
      ? { name, kind: file.kind, mime: file.mime, url } : null
    const Icon = file.link_state ? Link2 : file.kind === 'image' ? Image : file.kind === 'video' ? Film
      : file.kind === 'audio' ? Music2 : file.kind ? FileText : FileBox
    const previewLabel = t('Preview {{name}}', { name })
    const parent = parentPath(path)
    const identity = (
      <div className="model-file-entry">
        <span className="model-entry-icon file"><Icon size={18} /></span>
        <div className="model-entry-text">
          {asset ? (
            <button className="instance-file-name" title={path} aria-label={previewLabel} onClick={() => preview(asset)}>
              <strong>{name}</strong>
            </button>
          ) : <strong title={path}>{name}</strong>}
          {file.mtime != null && <small>{new Date(file.mtime * 1000).toLocaleString(locale, {
            dateStyle: 'medium', timeStyle: 'short',
          })}</small>}
          {mediaUrl && view === 'list' && file.size != null && (
            <small className="instance-compact-size">{modelSize(file.size)}</small>
          )}
          {file.link_state && <small>{file.link_state === 'broken' ? t('Link expired') : t('Linked file')}</small>}
          {searching && (
            <button
              className="model-result-location"
              title={t('Open containing folder: ') + parent}
              onClick={() => openFolder(parent)}
            >
              {parent || t('All folders')}
            </button>
          )}
          {file.read_only && <small>{t('Read-only')}</small>}
          {file.path_index !== undefined && file.path_index > 0 && <small>{t('Location')} {file.path_index + 1}</small>}
        </div>
      </div>
    )
    const size = modelSize(file.size)
    const actions = showActions && (
      <div className="model-row-actions">
        {mediaUrl && (
          <a className="icon-button" title={t('Download')} aria-label={t('Download {{name}}', { name })}
            href={url + '&download=true'} download={name}>
            <Download size={15} />
          </a>
        )}
        {canRename && !file.read_only && (
          <button
            className="icon-button"
            title={t('Rename')}
            aria-label={t('Rename ') + path}
            disabled={reading}
            onClick={() => manage({ kind: 'rename', file })}
          >
            <Pencil size={15} />
          </button>
        )}
        {canDelete && !file.read_only && (
          <button
            className="icon-button"
            title={file.link_state ? t('Remove link') : t(mediaUrl ? 'Delete file' : 'Delete model')}
            aria-label={t('Delete ') + path}
            disabled={reading}
            onClick={() => manage({ kind: 'delete', file })}
          >
            <Trash2 size={15} />
          </button>
        )}
      </div>
    )
    return view === 'list' ? (
      <tr key={key}>
        <td>{identity}</td>
        <td className="model-size">{size}</td>
        {showActions && <td>{actions}</td>}
      </tr>
    ) : (
      <li key={key} className="model-file-tile">
        {asset && (
          <button className="instance-file-cover" tabIndex={-1} aria-label={previewLabel} onClick={() => preview(asset)}>
            {asset.kind === 'image' && (
              <img key={url} src={url} alt="" loading="lazy" onError={(event) => { event.currentTarget.hidden = true }} />
            )}
            <Icon size={32} />
          </button>
        )}
        {identity}
        <div className="model-tile-footer">
          <span className="model-size">{size}</span>
          {actions}
        </div>
      </li>
    )
  })

  if (mediaUrl && view === 'tiles') {
    const folders = rows.filter((_, i) => entries[i].kind === 'folder')
    const files = rows.filter((_, i) => entries[i].kind === 'file')
    return <>
      {!!folders.length && <ul className="model-tile-grid instance-folder-grid">{folders}</ul>}
      {!!files.length && <ul className="model-tile-grid">{files}</ul>}
    </>
  }
  return view === 'list' ? (
    <table className="instance-model-table">
      <thead>
        <tr>
          <th scope="col">{t('Name')}</th>
          <th scope="col">{t('Size')}</th>
          {showActions && (
            <th scope="col" className="model-actions-heading">
              {t('Action')}
            </th>
          )}
        </tr>
      </thead>
      <tbody>{rows}</tbody>
    </table>
  ) : (
    <ul className="model-tile-grid">{rows}</ul>
  )
}

export default function InstanceFiles({
  area,
  label,
  instanceId,
  onOpenPlugins,
}: {
  area: 'models' | 'input' | 'output'
  label: string
  instanceId: string
  onOpenPlugins: () => void
}) {
  const { t } = useTranslation()
  const models = area === 'models'
  const unit = t(models ? 'models' : 'files')
  const [preview, setPreview] = useState<PreviewFile | null>(null)
  const client = useQueryClient()
  const [notice, setNotice] = useState('')
  const [view, setView] = useState<View>(models ? 'list' : 'tiles')
  const [folder, setFolder] = useState('')
  const [query, setQuery] = useState('')
  const [keyword, setKeyword] = useState('')
  const [folderOffset, setFolderOffset] = useState(0)
  const [searchOffset, setSearchOffset] = useState(0)
  const [action, setAction] = useState<FileAction | null>(null)
  const scrollArea = useRef<HTMLDivElement>(null)
  const revealPage = useRef(false)
  const url = '/instances/' + encodeURIComponent(instanceId) + (models ? '/models' : '/files/' + area)
  const offset = keyword ? searchOffset : folderOffset
  const pending = query.trim() !== keyword
  useEffect(() => {
    if (!pending) return
    const timer = window.setTimeout(() => {
      setKeyword(query.trim())
      setSearchOffset(0)
    }, 250)
    return () => window.clearTimeout(timer)
  }, [pending, query])

  const params = new URLSearchParams({
    ...(keyword ? { q: keyword } : { folder }), offset: String(offset), limit: String(pageSize),
  })
  const list = useQuery({
    ...resource<FileListing>(['instance-files', url, params.toString()], url + '?' + params),
    enabled: !pending,
    gcTime: 0,
  })
  const catalog = list.isError || pending ? undefined : list.data
  const reading = pending || list.isFetching
  const error = queryError(list.error)
  const entries: Entry[] = catalog?.items.map(item => item.directory
    ? { kind: 'folder', path: item.path }
    : { kind: 'file', path: item.path, file: item }) ?? []
  const canUpload = !!catalog?.features.includes('upload') && catalog.destinations.length > 0

  useLayoutEffect(() => {
    scrollArea.current?.scrollTo({ top: 0 })
    if (catalog && revealPage.current) {
      revealPage.current = false
      scrollArea.current?.parentElement?.scrollIntoView({ block: 'nearest' })
    }
  }, [folder, keyword, offset, catalog])

  function changePage(next: number) {
    revealPage.current = true
    if (keyword) setSearchOffset(next)
    else setFolderOffset(next)
  }

  function clearSearch() {
    setQuery('')
    setKeyword('')
    setSearchOffset(0)
  }

  function openFolder(path: string) {
    setFolder(path)
    clearSearch()
    setFolderOffset(0)
  }

  function openUpload(files?: File[], dropFolder?: string) {
    if (!catalog || !canUpload || reading || action) return
    const target = [dropFolder, keyword ? undefined : folder].find(
      (path) => path !== undefined && catalog.destinations.includes(path),
    )
    setAction({ kind: 'upload', folder: target ?? catalog.destinations[0], files })
  }

  return (
    <section className={'engine-panel instance-models' + (models ? '' : ' instance-media')} aria-label={t(label)}>
      <header className="panel-heading">
        <div className="model-panel-title">
          <h2>{t(label)}</h2>
          {catalog && !keyword && catalog.total <= pageSize && <span>{t('{{count}} total', { count: catalog.total })}</span>}
        </div>
        <div className="model-header-actions">
          <button
            className="small-button"
            disabled={reading}
            aria-label={t(models ? 'Refresh model list' : 'Refresh file list')}
            onClick={() => {
              setNotice('')
              void list.refetch()
            }}
          >
            <RefreshCw size={14} className={reading ? 'spin' : ''} />
            {t('Refresh')}
          </button>
          {canUpload && (
            <button
              className="small-button model-upload"
              disabled={reading}
              onClick={() => openUpload()}
            >
              <Upload size={14} />
              {t(models ? 'Upload model' : 'Upload files')}
            </button>
          )}
        </div>
      </header>
      <div className="model-browser-tools">
        <div className="filter-tabs model-view-tabs" role="group" aria-label={t(models ? 'Model view' : 'File view')}>
          {(
            [
              { id: 'list', label: t('List'), Icon: List },
              { id: 'tiles', label: t('Tile'), Icon: LayoutGrid },
            ] as const
          ).map(({ id, label, Icon }) => (
            <button
              key={id}
              aria-label={label + t(' view')}
              aria-pressed={view === id}
              className={view === id ? 'active' : ''}
              onClick={() => setView(id)}
            >
              <Icon size={15} />
              {label}
            </button>
          ))}
        </div>
        <label className="search-field model-search">
          <Search size={15} />
          <input
            type="search"
            maxLength={256}
            aria-label={t(models ? 'Search models' : 'Search files')}
            placeholder={t(models ? 'Search all models' : 'Search all files')}
            value={query}
            onChange={e => e.target.value ? setQuery(e.target.value) : clearSearch()}
            onKeyDown={e => { if (e.key === 'Escape') clearSearch() }}
          />
        </label>
      </div>
      {notice && (
        <p className="inline-message" role="status">
          {localizeMessage(notice, t)}
        </p>
      )}
      {catalog && (catalog.limited || !catalog.features.length) && (
        <div className="model-read-only">
          <p className="field-help">{models
            ? t('Current model directory is read-only. Manage files via service address by enabling the model management plugin and using a writable directory.')
            : catalog.limited
              ? t('Only top-level files are shown. Enable the latest Studio Manager to browse subfolders, rename or delete files.')
              : t('This folder is read-only.')}</p>
          {(models || catalog.limited) && <button className="text-button" onClick={onOpenPlugins}>
            {t('View instance plugin')}
            <ChevronRight size={13} />
          </button>}
        </div>
      )}
      {error && (
        <p className="inline-message bad" role="alert">
          {localizeMessage(error, t)}
          {(folder || keyword) && <button className="text-button" onClick={() => openFolder('')}>
            {t('All folders')}
          </button>}
        </p>
      )}
      {reading && !catalog && (
        <p className="model-browser-empty" role="status">
          {t(models ? 'Reading models...' : 'Loading files…')}
        </p>
      )}
      {catalog && (
        <FileDropZone label={models ? t('Model Files Area') : t(label)} enabled={canUpload && !reading && !action} onFiles={openUpload}>
          {keyword ? (
            <div className="model-search-results">
              <span role="status">{t('Search results ·')} {catalog.total.toLocaleString()} {unit}</span>
              <button className="text-button" onClick={clearSearch}>
                <ArrowLeft size={14} />
                {t('Return to folder')}
              </button>
            </div>
          ) : (
            <nav className="model-breadcrumbs" aria-label={t(models ? 'Model folder path' : 'Folder path')}>
              <FolderOpen size={16} />
              <button
                aria-current={!folder ? 'location' : undefined}
                onClick={() => openFolder('')}
              >
                {models ? t('All folders') : area}
              </button>
              {folder &&
                folder.split('/').map((part, i, parts) => (
                  <Fragment key={i}>
                    <ChevronRight size={13} />
                    <button
                      aria-current={i === parts.length - 1 ? 'location' : undefined}
                      onClick={() => openFolder(parts.slice(0, i + 1).join('/'))}
                    >
                      {part}
                    </button>
                  </Fragment>
                ))}
            </nav>
          )}
          <div className="model-browser-content" ref={scrollArea} aria-busy={reading}>
            {entries.length > 0 ? (
              <FileEntries
                mediaUrl={models ? undefined : '/api' + url + '/file?revision=' + encodeURIComponent(catalog.revision)}
                preview={setPreview}
                entries={entries}
                view={view}
                searching={!!keyword}
                features={catalog.features}
                reading={reading}
                openFolder={openFolder}
                manage={setAction}
              />
            ) : (
              <div className="model-browser-empty" role="status">
                {keyword ? <Search size={24} /> : <FolderOpen size={24} />}
                {keyword ? t(models ? 'No matching models found' : 'No matching files found') : t('This folder is empty')}
              </div>
            )}
          </div>
          <Pager offset={offset} limit={pageSize} total={catalog.total} onChange={changePage} />
        </FileDropZone>
      )}
      {preview && <AssetPreviewDialog asset={preview} close={() => setPreview(null)} />}
      {catalog && action && (
        <InstanceFileForm
          models={models}
          action={action}
          url={url}
          revision={catalog.revision}
          close={() => setAction(null)}
          saved={(result) => {
            setAction(null)
            setNotice(result)
            void list.refetch()
            if (models) void client.invalidateQueries({ queryKey: ['model-files', instanceId] })
          }}
        />
      )}
    </section>
  )
}
