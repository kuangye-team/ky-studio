import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Check, Download, FolderOpen, HardDrive, Monitor, RefreshCw } from 'lucide-react'
import { useState } from 'react'
import { api, post } from '../../shared/api/client'
import { commit, queryError } from '../../shared/api/query'
import { useTranslation } from '../../shared/i18n'
import { DialogAction, Select } from '../../shared/ui'
import { formatSize } from '../../shared/utils/format'
import FolderPicker from '../instances/editor/FolderPicker'
import { endpoint, ffmpegQuery, ffmpegSetup, ready, sources, tools, transferring, type FFmpeg, type Source } from './ffmpeg'

type Action = { action: 'system'; directory: string } | { action: 'download'; source: Source } | { action: 'downloaded' }

function InstallationInfo({ data, mode, modified, disabled, busy, onUse }: {
  data: FFmpeg
  mode: FFmpeg['mode']
  modified?: boolean
  disabled: boolean
  busy: boolean
  onUse: () => void
}) {
  const { t } = useTranslation()
  const system = mode === 'system'
  const Icon = system ? Monitor : HardDrive
  const copy = data[mode]
  const available = ready(copy)
  const canDownload = !system && !available && data.download.total > 0 && !transferring(data)
  return <>
    <div className="component-heading">
      <Icon size={17} />
      <strong>
        {t(system ? 'System version' : 'Workspace copy')}
        {canDownload && <span>{formatSize(data.download.total)}</span>}
      </strong>
      {canDownload || modified || (available && data.mode !== mode) ? (
        <DialogAction icon={canDownload ? Download : Check} className="primary" disabled={disabled} busy={busy} onClick={onUse}>
          {t(canDownload ? 'Download and use' : system ? 'Use system version' : 'Use downloaded copy')}
        </DialogAction>
      ) : available && <span className="status completed" role="status">
        <Check size={13} />{t('In use')}
      </span>}
    </div>
    {(system || available) && <dl className="component-tools">
      {tools.map(name => {
        const { path, version } = copy[name]
        return <div key={name}>
          <dt>{name}</dt>
          <dd className={version ? undefined : 'unavailable'}>{version ?? t(path ? 'Could not start' : 'Not found')}</dd>
          {path && <dd className="component-path" dir="auto">{path}</dd>}
        </div>
      })}
    </dl>}
  </>
}

function DownloadProgress({ download }: { download: FFmpeg['download'] }) {
  const { t } = useTranslation()
  const { downloaded, total, status, source } = download
  const downloading = status === 'downloading'
  const label = t(downloading ? 'Downloading' : status === 'testing' ? 'Checking download speeds…' : 'Installing FFmpeg…')
  return <div className="component-progress" role="status">
    <div className="field-line">
      <span>{label}{source && ' · ' + t(sources[source])}</span>
      {downloading && <span>{formatSize(downloaded)}{total > 0 && ' / ' + formatSize(total)}</span>}
    </div>
    <progress aria-label={label} value={downloading && total > 0 ? downloaded : undefined} max={total || 1} />
  </div>
}

export default function Components({ desktop }: { desktop: boolean }) {
  const { t } = useTranslation()
  const client = useQueryClient()
  const [folderPicker, setFolderPicker] = useState(false)
  const [folder, setFolder] = useState<string>()
  const [source, setSource] = useState<Source>()
  const query = useQuery({ ...ffmpegQuery, staleTime: 1000 })
  const change = useMutation({
    mutationFn: (action: Action) => api<FFmpeg>(endpoint, post(action)),
    onSuccess: (next, action) => {
      commit(client, ffmpegQuery.queryKey, next)
      if (action.action === 'system') setFolder(undefined)
      else setSource(undefined)
    },
    onError: () => { void query.refetch() },
  })
  const { data } = query
  const setup = data && ffmpegSetup(data)
  const selected = source ?? data?.source ?? 'auto'
  const active = transferring(data)
  const busy = active || change.isPending
  const directory = folder ?? data?.directory ?? ''
  const modified = directory !== data?.directory
  const systemAction = change.variables?.action === 'system'
  const error = queryError(change.error)
  const downloadError = (!systemAction && error) || data?.download.error

  function editFolder(value: string) {
    setFolder(value === data?.directory ? undefined : value)
    if (systemAction) change.reset()
  }

  function workspaceCopy(state: FFmpeg) {
    if (active) return <DownloadProgress download={state.download} />
    if (ready(state.downloaded)) return null
    if (!state.download.total) return <p>{t('Downloads are unavailable for this computer. Use a system installation.')}</p>
    return <>
      <p>{t(state.mode === 'downloaded'
        ? 'The workspace copy is unavailable. Download it again or use the system version.'
        : 'Download ffmpeg and ffprobe for this workspace only.')}</p>
      <div className="component-source">
        <span className="field-label">{t('Download Source')}</span>
        <Select fitToSpace disabled={busy} label={t('Download Source')} value={selected}
          options={Object.entries(sources).map(([value, label]) => ({ value, label: t(label) }))}
          onChange={value => setSource(value as Source)} />
      </div>
      {selected === 'auto' && <p>{t('Tries the fastest source first and switches if it fails.')}</p>}
    </>
  }

  return <div className="component-settings">
    <div>
      <div className="field-line">
        <h3>{t('FFmpeg toolkit')}</h3>
        <DialogAction icon={RefreshCw} className="text-button" disabled={busy} busy={query.isFetching && !active}
          onClick={() => { change.reset(); void query.refetch() }}>
          {t('Refresh')}
        </DialogAction>
      </div>
      <p>
        {setup ? <strong className="component-guidance" role="status">
          {t(setup === 'installing'
            ? 'You can generate images and videos once FFmpeg is installed.'
            : 'To generate images and videos, install FFmpeg or choose an available version.')}
        </strong> : t('Checks imported files and creates video covers.')}
        {!desktop && ' ' + t('Changes apply to the computer running this workspace.')}
      </p>
    </div>
    {query.isPending && <p role="status">{t('Checking…')}</p>}
    {query.isError && <p className="inline-message bad" role="alert">{t(queryError(query.error))}</p>}
    {data && <>
      <section>
        <InstallationInfo data={data} mode="system" modified={modified} disabled={busy} busy={change.isPending && systemAction}
          onUse={() => change.mutate({ action: 'system', directory: directory.trim() })} />
        {!ready(data.system) && <p>{t('Choose a folder containing both tools or download the workspace copy.')}</p>}
        <div className="folder-line">
          <input value={directory} aria-label={t('FFmpeg folder')} placeholder={t('Find automatically')}
            spellCheck={false} disabled={busy} onChange={event => editFolder(event.target.value)} />
          <DialogAction className="secondary" icon={FolderOpen} disabled={busy}
            onClick={() => setFolderPicker(true)} aria-label={t('Choose folder')} title={t('Choose folder')} />
          {modified && <button className="text-button" disabled={busy} onClick={() => editFolder(data.directory)}>{t('Cancel')}</button>}
        </div>
        {folderPicker && <FolderPicker value={directory} close={() => setFolderPicker(false)}
          choose={path => { editFolder(path); setFolderPicker(false) }} />}
        {systemAction && error && <p className="inline-message bad" role="alert">{t(error)}</p>}
      </section>
      <section>
        <InstallationInfo data={data} mode="downloaded" disabled={busy} busy={change.isPending && !systemAction}
          onUse={() => change.mutate(ready(data.downloaded)
            ? { action: 'downloaded' }
            : { action: 'download', source: selected })} />
        {workspaceCopy(data)}
        {downloadError && <p className="inline-message bad" role="alert">{t(downloadError)}</p>}
      </section>
    </>}
  </div>
}
