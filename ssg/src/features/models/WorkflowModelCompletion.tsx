import { useQuery } from '@tanstack/react-query'
import { isMissingTransfer, isTransferring, transferPath, useModelTransfer, type ModelTransfer } from './tasks'
import { localizeMessage, useTranslation } from '../../shared/i18n'
import { Check, Download, ExternalLink, FileBox, Link2, LoaderCircle, PackageOpen, Play, RefreshCw, Square, Upload } from 'lucide-react'
import { useCallback, useEffect, useId, useRef, useState, type KeyboardEvent } from 'react'
import { api, message, post } from '../../shared/api/client'
import { loaderSetting } from './loader'
import { hasPublicLibrary } from '../instances/scenes'
import type { Instance } from '../instances/types'
import type { DownloadDetails, ModelFile, VoiceModelPackage, WorkflowFileChoice } from './types'
import type { Workflow } from '../creation/types'
import { fileName, modelSize } from '../../shared/utils/format'
import { uploadInstanceFile } from '../instances/files/uploadFile'
import { automaticDownload, downloadSources, mirrorName, mirrorPreview, normalizeMirror } from './files'
import { useMirrors } from './useMirrors'
import { DialogAction, Modal, Select } from '../../shared/ui'
import { LicenseNotice } from '../licenses/LicenseNotice'
import { fileLicense } from '../licenses/terms'
import './workflow-completion.css'

interface Details {
  file: Pick<ModelFile, 'path' | 'directory' | 'filename' | 'size_bytes'> & DownloadDetails & {display_folder?: string; required_files?: string[][]; public_source?: {size_bytes: number}}
  exists: boolean | null
  revision: string
  can_upload: boolean
  can_download: boolean
  download_error: string | null
  link_root: string | null
  task: ModelTransfer | null
}
interface CompletionProps {
  instance: Instance
  workflow: Workflow
  initialFileId: string
  paths: Record<string, string>
  voicePackage?: VoiceModelPackage
  close: () => void
  completed: (fileId: string, path: string) => void
}

function CompletionPanel({
  instanceId, workflow, file, path, autodl, busy, setBusy, completed,
}: {
  instanceId: string
  workflow: Workflow
  file: WorkflowFileChoice | VoiceModelPackage
  path: string
  autodl: boolean
  busy: boolean
  setBusy: (busy: boolean) => void
  completed: CompletionProps['completed']
}) {
  const { t } = useTranslation()
  const [installed, setInstalled] = useState(false)
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')
  const [selected, setSelected] = useState<File | null>(null)
  const [source, setSource] = useState('')
  const [customUrl, setCustomUrl] = useState('')
  const [mirrorBase, setMirrorBase] = useState('')
  const [mirrors, saveMirrors] = useMirrors()
  const [subdirectory, setSubdirectory] = useState('')
  const [task, setTask] = useState<ModelTransfer | null>(null)
  const [command, setCommand] = useState<'stop' | 'retry' | null>(null)
  const [review, setReview] = useState({ attempt: 0, afterInstall: false })
  const callback = useRef(completed)
  callback.current = completed
  const base = '/instances/' + encodeURIComponent(instanceId)
  const endpoint = base + '/model-files'
  const voiceVersion = 'voice_version' in file ? file.voice_version : undefined
  const artifactId = 'voice_version' in file ? file.artifact_id : undefined
  const selection = voiceVersion ?? loaderSetting(file, path)
  const body = { workflow_id: workflow.id, file_id: file.id, path: selection, ...(artifactId && { artifact_id: artifactId }) }
  const inspection = useQuery({
    queryKey: ['completion', endpoint, body, review.attempt],
    gcTime: 0, refetchOnReconnect: false,
    queryFn: ({ signal }) => api<Details>(endpoint + '/completion', { ...post(body), signal }),
  })
  const details = inspection.data
  const resolved = details?.file
  const resolvedPath = resolved?.path ?? path
  const name = fileName(resolvedPath)
  const weightSize = ('sizes' in file ? file.sizes[resolvedPath] : file.size_bytes) ?? resolved?.size_bytes
  const target = file.directory + '/' + resolvedPath
  const folder = voiceVersion ? target : target.slice(0, target.lastIndexOf('/'))
  const lora = file.directory === 'loras'
  const extension = name.slice(name.lastIndexOf('.')).toLowerCase()
  const acceptedTypes = voiceVersion ? '.zip,.tar,.tar.gz,.tgz,.tar.bz2,.tar.xz'
    : lora ? '.safetensors,.ckpt,.pt,.pt2,.bin,.pth,.sft,.pkl' : extension
  const urls = downloadSources(resolved?.download_urls ?? [], mirrors)
  const autoOptions = automaticDownload(urls)
  const bundle = urls.find(item => !item.mirrorBase && item.files && Object.keys(item.files).length > 0)
  const publicArchive = voiceVersion && autodl ? resolved?.public_path : null
  const core = resolved?.required_files
  const allowsSingle = core?.length === 1 && core[0].length === 1
  const sources = [
    ...(autoOptions ? [{ label: t('Automatic'), value: 'auto' }] : []),
    ...(publicArchive ? [{ label: t('AutoDL Public Library'), value: 'autodl' }] : []),
    ...urls.map(({ label, url, project }) => ({
      label: urls.filter(item => item.label === label).length > 1 ? label + ' · ' + project.split(':')[1] : label,
      value: url,
    })),
    ...(bundle ? [{ label: t('Custom mirror'), value: 'custom-mirror' }] : []),
    ...(allowsSingle ? [{ label: t('Custom Single File Link'), value: 'custom-file' }] : []),
    { label: voiceVersion ? t('Custom Archive Link') : t('Custom Link'), value: 'custom' },
  ]
  const selectedSource = sources.find(item => item.value === source)?.value ?? sources[0].value
  const automatic = selectedSource === 'auto'
  const singleFile = selectedSource === 'custom-file'
  const custom = selectedSource === 'custom' || singleFile
  const customArchive = voiceVersion && custom && !singleFile
  const fromLibrary = selectedSource === 'autodl'
  const enteringMirror = selectedSource === 'custom-mirror'
  const chosen = enteringMirror ? bundle : urls.find(item => item.url === selectedSource)
  const mirror = enteringMirror ? normalizeMirror(mirrorBase) : chosen?.mirrorBase
  const mirrorFiles = Object.values(chosen?.files ?? {})
  const preview = mirror && mirrorFiles.length ? mirrorPreview(mirror, mirrorFiles[0]) : undefined
  const invalidMirror = enteringMirror && !!mirrorBase.trim() && !preview
  const address = automatic ? '' : enteringMirror ? mirrorBase : custom ? customUrl : fromLibrary ? publicArchive || '' : selectedSource
  const size = voiceVersion && !custom
    ? (fromLibrary ? resolved?.public_source?.size_bytes : automatic ? urls[0].size_bytes : chosen?.size_bytes)
    : weightSize
  const active = task && isTransferring(task)

  function saveMirror() {
    if (!mirror || !bundle || !preview) return
    const url = mirrorPreview(mirror, bundle.url)
    if (!url) return
    if (!mirrors.some(item => item.base === mirror)) {
      saveMirrors([...mirrors, { name: mirrorName(mirror), base: mirror }])
    }
    setSource(url)
  }

  useEffect(() => {
    setError(inspection.error ? message(inspection.error) : details?.task?.error ?? '')
    if (!details) return
    setTask(details.task)
    if (details.exists) callback.current(file.id, details.file.path)
    else if (review.afterInstall) setError(details.exists === false
      ? t('Files still missing after installation; check model source.')
      : t('Installation complete; model readiness unconfirmed for now.'))
  }, [details, inspection.error, file.id, review.afterInstall])

  const updateTask = useCallback((update: ModelTransfer) => {
    setTask(update)
    setError('')
    if (update.status === 'completed') {
      if (voiceVersion) {
        setReview(last => ({ attempt: last.attempt + 1, afterInstall: true }))
      } else {
        setNotice(update.kind === 'upload' ? t('File uploaded.') : t('File downloaded.'))
        setInstalled(true)
        callback.current(file.id, resolvedPath)
      }
    } else if (update.status === 'failed') {
      setError(update.error || t('The transfer could not finish. Check the destination and try again.'))
    }
  }, [voiceVersion, file.id, resolvedPath])

  const stopping = command === 'stop' || task?.status === 'stopping'
  const progressLabel = stopping ? t('Stopping…')
    : task?.status === 'queued' ? t('Waiting to start')
    : task?.phase === 'testing' ? t('Comparing download speeds…')
    : task?.phase === 'extract' ? t('Extracting model files…')
    : task?.phase === 'install' ? t('Installing models')
    : task?.phase === 'publish' ? t('Saving model file…')
    : task?.phase === 'upload' ? t('Uploading…')
    : t('Downloading')
  const progress = useModelTransfer(instanceId, active && details && !command ? task.id : null)
  const handleTransferError = useCallback((error: unknown) => {
    if (isMissingTransfer(error)) {
      // A record can disappear in Studio Manager after the file has been saved.
      setTask(null)
      setReview(last => ({ attempt: last.attempt + 1, afterInstall: false }))
    } else {
      setError(message(error))
    }
  }, [])
  useEffect(() => {
    if (progress.error) handleTransferError(progress.error)
    else if (progress.data) updateTask(progress.data)
  }, [progress.data, progress.error, updateTask, handleTransferError])

  async function controlTransfer(action: 'stop' | 'retry') {
    if (!task?.actions.includes(action) || busy) return
    setBusy(true)
    setCommand(action)
    setError('')
    try {
      updateTask(await api<ModelTransfer>(transferPath(instanceId, task.id) + '/' + action, { method: 'POST' }))
    } catch (e) {
      handleTransferError(e)
    } finally {
      setCommand(null)
      setBusy(false)
    }
  }

  async function prepare(action: 'upload' | 'download' | 'link') {
    if (!details || busy || active || (action === 'download' && enteringMirror && !preview)) return
    setBusy(true)
    setError('')
    setNotice(action === 'upload' ? t('Uploading; keep this window open…') : '')
    try {
      let completedPath = resolvedPath
      let success: string
      if (action === 'download') {
        const options = post(fromLibrary ? body : automatic ? { ...body, ...autoOptions } : {
          ...body, url: chosen?.originalUrl ?? chosen?.url ?? address.trim(), custom,
          ...(mirror && { mirror_base: mirror }),
          ...(singleFile && { single_file: true }),
          ...(customArchive && subdirectory.trim() && { subdirectory: subdirectory.trim() }),
        })
        options.headers = { ...options.headers, 'If-Match': details.revision }
        updateTask(await api<ModelTransfer>(endpoint + (fromLibrary ? '/extract-public' : '/download'), options))
        return
      }
      if (action === 'upload') {
        if (!selected) return
        if (voiceVersion) {
          const form = new FormData()
          for (const [key, value] of Object.entries(body)) form.append(key, value)
          form.append('file', selected)
          updateTask(await api<ModelTransfer>(endpoint + '/upload', {
            method: 'POST', headers: { 'If-Match': details.revision }, body: form,
          }))
          setSelected(null)
          return
        }
        const targetName = lora ? selected.name : name
        await uploadInstanceFile(base + '/models', details.revision, folder, selected, targetName)
        completedPath = resolvedPath.slice(0, resolvedPath.lastIndexOf('/') + 1) + targetName
        success = t('File uploaded.')
        setSelected(null)
      } else {
        const result = await api<{ existing: string[]; unavailable: string[] }>(base + '/public-models', post(body))
        if (result.unavailable.length) throw new Error(t('The public library file is not found on the instance, and please choose to download or upload.'))
        success = result.existing.length ? t('Model file found.') : t('A soft link has been created and the model is ready.')
      }
      setInstalled(true)
      setNotice(success)
      callback.current(file.id, completedPath)
    } catch (e) {
      setError(message(e))
    } finally {
      setBusy(false)
    }
  }

  function pickFile(picked: File) {
    const suffix = picked.name.slice(picked.name.lastIndexOf('.')).toLowerCase()
    let reason = ''
    if (!picked.size) reason = t('This document is empty. Please re-select.')
    else if (lora && !acceptedTypes.split(',').includes(suffix)) reason = t('Choose a LoRA model file.')
    else if (voiceVersion && !acceptedTypes.split(',').some(ext => picked.name.toLowerCase().endsWith(ext))) {
      reason = t('Select a model compression package in ZIP or TAR format.')
    } else if (!voiceVersion && !lora && picked.name !== name && picked.name !== resolved?.filename) {
      reason = t('Choose the file required by this workflow: “{{name}}”.', { name })
    }
    setError(reason)
    setSelected(reason ? null : picked)
  }

  return (
    <div className="completion-panel">
      <div className="completion-target">
        <FileBox size={21} aria-hidden="true" />
        <div><strong>{'voice_version' in file ? file.filename : name}</strong><small>{size != null && modelSize(size) + ' · '}{resolved?.display_folder || 'models/' + folder}/</small></div>
      </div>
      {details && <LicenseNotice variant="file" license={fileLicense(file, resolvedPath, workflow)}
        unverified={custom || !!selected} />}
      {!details && !error && <p className="field-help" role="status"><LoaderCircle size={14} className="spin" /> {t('Viewing models…')}</p>}
      {installed || details?.exists ? (
        <p className="inline-message good" role="status"><Check size={16} />{voiceVersion ? t('Model is ready.') : notice || t('Model file found.')}</p>
      ) : details && (
        <fieldset className="completion-actions" disabled={busy}>
          <section>
            <h3><Download size={16} />{voiceVersion ? t('Install Model') : t('Online Downloads')}</h3>
            {task && (task.status === 'stopped' || task.actions.includes('retry')) && <div className="completion-row">
              {task.status === 'stopped' && <p role="status">{t('Transfer stopped.')}</p>}
              {task.actions.includes('retry') && <DialogAction icon={Play} className="secondary" busy={command === 'retry'}
                onClick={() => void controlTransfer('retry')}>{task.status === 'stopped' ? t('Resume download') : t('Retry')}</DialogAction>}
            </div>}
            {active ? (
              <div className="completion-row">
                <p className="inline-message" role="status">
                  <LoaderCircle size={15} className="spin" />
                  {progressLabel}
                  {task.status === 'running' && (task.phase === 'download' || task.phase === 'upload') && <> · {modelSize(task.received)}{task.total ? ' / ' + modelSize(task.total) : ''}</>}
                  {!stopping && task.phase !== 'testing' && t('It will continue after closing.')}
                </p>
                {task.actions.includes('stop') && (
                  <DialogAction icon={Square} className="secondary" busy={stopping}
                    onClick={() => void controlTransfer('stop')}>{task.kind === 'download' ? t('Stop download')
                      : task.kind === 'upload' ? t('Cancel upload') : t('Stop installation')}</DialogAction>
                )}
              </div>
            ) : (
              <div className="completion-download">
                <Select label={t('Download Source')} value={selectedSource} options={sources}
                  onChange={(value) => { setSource(value); setError('') }} />
                <div className="completion-row">
                  {automatic ? <small className="field-help completion-auto">
                    {urls.length > 1 ? t('Tries the fastest source first and switches if it fails.') : urls[0].label}
                  </small> : <input type={fromLibrary ? 'text' : 'url'} aria-label={enteringMirror ? t('Mirror address') : fromLibrary ? t('Public archive path') : customArchive ? t('Model archive URL') : t('Model Download Source')}
                    placeholder={enteringMirror ? 'https://example.com/hg' : customArchive ? t('Paste links to model compression packages') : t('Paste links to model files')}
                    autoComplete="off" spellCheck={false} readOnly={!custom && !enteringMirror} value={address}
                    aria-invalid={invalidMirror}
                    onChange={(e) => { (enteringMirror ? setMirrorBase : setCustomUrl)(e.target.value); setError('') }} />}
                  <DialogAction icon={fromLibrary ? PackageOpen : Download} className="primary"
                    disabled={(!automatic && !address.trim()) || invalidMirror || !details.can_download} onClick={() => void prepare('download')}>
                    {fromLibrary ? t('Extract and install') : voiceVersion ? t('Download and Install') : t('Download to instance')}
                  </DialogAction>
                </div>
                {enteringMirror && <div className="mirror-help">
                  <small className="field-help">
                    {invalidMirror ? t('Enter an HTTP or HTTPS mirror address without login details, a query or a fragment.')
                      : t('Enter the mirror address, including any folder path. All {{fileCount}} files will be downloaded and checked.', { fileCount: mirrorFiles.length })}
                  </small>
                  {preview && <button type="button" className="text-button" onClick={saveMirror}>
                    {t(mirrors.some(item => item.base === mirror) ? 'Use saved mirror' : 'Save to General settings')}
                  </button>}
                </div>}
                {preview && <details className="mirror-preview">
                  <summary>{t('Preview a download link')}</summary>
                  <code>{preview}</code>
                </details>}
                {customArchive && <label className="completion-subdirectory">{t('Folder inside the archive (optional)')}
                  <input value={subdirectory} placeholder={t('For instance, models/VoiceModel')} spellCheck={false}
                    onChange={(e) => setSubdirectory(e.target.value)} />
                </label>}
              </div>
            )}
            {!details.can_download && <small className="field-help">{t('Enable the model management plugin in the example and confirm that the folder is writeable.')}</small>}
            {!voiceVersion && !active && <small className="field-help">{t('Save as {{name}}', { name })}</small>}
            {details.download_error && !task && <small className="field-help">{localizeMessage(details.download_error, t)}</small>}
            {voiceVersion && chosen && !enteringMirror && <a className="text-button" href={chosen.originalUrl ?? address}
              target="_blank" rel="noreferrer">
              {chosen.files ? t('View model files in browser') : t('Download compression packages in browser')}
              <ExternalLink size={14} aria-hidden="true" />
            </a>}
          </section>
          <section>
            <h3><Upload size={16} />{voiceVersion ? t('Upload Model Package') : t('Manual Upload')}</h3>
            {details.can_upload ? (
              <div className="completion-row">
                <label className="completion-picker">
                  <Upload size={15} /><span>{selected?.name || (voiceVersion ? t('Select or drop a model archive') : t('Select or drop a model file'))}</span>
                  <input type="file" disabled={!!active} accept={acceptedTypes} aria-label={voiceVersion ? t('Select a model archive') : t('Select model file')} onChange={(e) => {
                    const picked = e.target.files?.[0]
                    if (picked) pickFile(picked)
                    e.target.value = ''
                  }} />
                </label>
                <DialogAction icon={Upload} className="secondary" disabled={!selected || !!active} onClick={() => void prepare('upload')}>
                  {voiceVersion ? t('Upload and Install') : t('Upload to instance')}
                </DialogAction>
              </div>
            ) : <p className="field-help">{t('This folder is not available for uploading. Please check the model management settings of the instance.')}</p>}
            {!voiceVersion && selected && selected.name !== name && <p className="field-help">{lora ? t('After uploading, the selected file will be {{name}}.', { name: selected.name }) : t('The upload will be saved as {{name}}.', { name })}</p>}
          </section>
          {autodl && !voiceVersion && (
            <section>
              <h3><Link2 size={16} />{t('Link from AutoDL')}</h3>
              {resolved?.public_link_command ? (
                <>
                  <p className="field-help">{details.link_root
                    ? t('Use a public model that is mounted on the instance. You can also copy the command to the instance terminal.')
                    : t('Use a public model that is mounted on the instance. You can also install the following commands in the ComfyUI directory.')}</p>
                  <pre tabIndex={0} className="completion-command">{resolved.public_link_command}</pre>
                  <DialogAction icon={Link2} className="secondary" disabled={!!active} onClick={() => void prepare('link')}>
                    {t('Link model files')}
                  </DialogAction>
                </>
              ) : <p className="field-help">{t('The public library does not contain this model.')}</p>}
            </section>
          )}
        </fieldset>
      )}
      {busy && !command && <p className="field-help" role="status">{notice || t('Working…')}</p>}
      {error && <p className="inline-message bad" role="alert">
        {localizeMessage(error, t)}
        {(!details || active) && <DialogAction icon={RefreshCw} className="text-button"
          onClick={() => setReview(last => ({ ...last, attempt: last.attempt + 1 }))}>{t('Review')}</DialogAction>}
      </p>}
    </div>
  )
}

export default function WorkflowModelCompletion({ instance, workflow, initialFileId, paths, voicePackage, close, completed }: CompletionProps) {
  const { t } = useTranslation()
  const [activeId, setActiveId] = useState(initialFileId)
  const [busy, setBusy] = useState(false)
  const tabs = useRef<HTMLDivElement>(null)
  const id = useId()
  const files = voicePackage ? [voicePackage] : [...workflow.files, ...workflow.optional_models.filter((item) => paths[item.id])]
  const file = files.find((item) => item.id === activeId) ?? files[0]
  if (!file) return null

  function navigate(e: KeyboardEvent<HTMLDivElement>) {
    const keys = ['ArrowLeft', 'ArrowRight', 'Home', 'End']
    if (busy || !keys.includes(e.key)) return
    e.preventDefault()
    const index = files.findIndex((entry) => entry.id === file.id)
    const next = e.key === 'Home' ? 0 : e.key === 'End' ? files.length - 1
      : (index + (e.key === 'ArrowRight' ? 1 : -1) + files.length) % files.length
    setActiveId(files[next].id)
    tabs.current?.querySelectorAll<HTMLButtonElement>('[role="tab"]')[next]?.focus()
  }

  return (
    <Modal title={t('Add missing files')} wide close={() => { if (!busy) close() }}>
      <div className="modal-body completion-body">
        {!voicePackage && <div role="tablist" aria-label={t('Workflow model files')} className="completion-tabs" ref={tabs} onKeyDown={navigate}>
          {files.map((item) => (
            <button key={item.id} type="button" role="tab" id={id + item.id}
              aria-selected={item.id === file.id} aria-controls={id + '-panel'}
              title={item.path} tabIndex={item.id === file.id ? 0 : -1} disabled={busy} onClick={() => setActiveId(item.id)}>
              {t(item.label)}
            </button>
          ))}
        </div>}
        <div role={voicePackage ? undefined : 'tabpanel'} id={id + '-panel'} aria-labelledby={voicePackage ? undefined : id + file.id}>
          <CompletionPanel key={instance.id + '/' + file.id + '/' + (paths[file.id] ?? file.path)}
            instanceId={instance.id} workflow={workflow}
            file={file} path={paths[file.id] ?? file.path} autodl={hasPublicLibrary(instance.scene)}
            busy={busy} setBusy={setBusy} completed={completed} />
        </div>
      </div>
    </Modal>
  )
}
