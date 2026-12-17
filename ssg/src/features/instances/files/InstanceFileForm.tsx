import { localizeMessage, sourceMessage, useTranslation } from '../../../shared/i18n'
import { useEffect, useRef, useState, type FormEvent } from 'react'
import { FileBox, Save, Trash2, Unlink, Upload, X } from 'lucide-react'
import { api, message } from '../../../shared/api/client'
import { DialogAction, Modal } from '../../../shared/ui'
import ModelFolderTree from './ModelFolderTree'
import { fileName, modelSize } from '../../../shared/utils/format'
import { uploadInstanceFile } from './uploadFile'
import type { FileAction } from './types'

const fileLabels = { upload: 'Upload files', rename: 'Rename file', delete: 'Delete file' }
const modelLabels = { upload: 'Upload model', rename: 'Rename model', delete: 'Delete model' }
const modelTypes = '.safetensors,.ckpt,.pt,.pt2,.pth,.sft,.bin,.pkl,.gguf,.onnx'
export default function InstanceFileForm({
  models,
  action,
  url,
  revision,
  close,
  saved,
}: {
  models: boolean
  action: FileAction
  url: string
  revision: string
  close: () => void
  saved: (notice: string) => void
}) {
  const { t } = useTranslation()
  const original = action.kind === 'upload' ? '' : fileName(action.file.path)
  const linked = action.kind !== 'upload' && !!action.file.link_state
  const title = linked ? (action.kind === 'rename' ? t('Rename link') : t('Remove link')) : t((models ? modelLabels : fileLabels)[action.kind])
  let prompt = linked ? t('Current link') : t(models ? 'Current model' : 'Current file')
  if (action.kind === 'delete') {
    prompt = {
      linked: t('Remove this link? The original model file will be retained.'),
      broken: t('Remove this invalid link?'),
      file: t(models ? 'Permanently delete this model from the instance?' : 'Permanently delete this file from the instance?'),
    }[action.file.link_state ?? 'file']
  }
  const [name, setName] = useState(original)
  const [folder, setFolder] = useState(action.kind === 'upload' ? action.folder : '')
  const [files, setFiles] = useState<File[]>(action.kind === 'upload' ? action.files ?? [] : [])
  const [uploaded, setUploaded] = useState(0)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const filenameInput = useRef<HTMLInputElement>(null)
  const extension = original.includes('.') ? original.slice(original.lastIndexOf('.')) : ''
  const selectLabel = t(models ? 'Select model file' : 'Select files')
  const uploadedMessage = (count: number) => sourceMessage(models ? 'Uploaded {{count}} models.' : 'Uploaded {{count}} files.', { count })
  const typed = name.trim()
  const newName = typed && !typed.toLowerCase().endsWith(extension.toLowerCase()) ? typed + extension : typed

  useEffect(() => {
    if (!filenameInput.current) return
    filenameInput.current.focus()
    filenameInput.current.setSelectionRange(0, original.length - extension.length)
  }, [original, extension])

  function dismiss() {
    if (busy) return
    if (uploaded) saved(uploadedMessage(uploaded))
    else close()
  }

  async function submit(event: FormEvent) {
    event.preventDefault()
    if (busy) return
    setError('')
    setBusy(true)
    try {
      if (action.kind === 'upload') {
        if (!files.length || (models && !folder)) return
        for (const file of files) {
          try {
            await uploadInstanceFile(url, revision, folder, file)
          } catch (e) {
            setError(sourceMessage('Could not upload “{{name}}”. {{reason}}', { name: file.name, reason: message(e) }))
            return
          }
          setFiles((pending) => pending.slice(1))
          setUploaded((count) => count + 1)
        }
        const count = uploaded + files.length
        saved(models && count === 1 ? sourceMessage('Uploaded “{{name}}” to {{folder}}.', { name: files[0].name, folder }) : uploadedMessage(count))
      } else {
        const { path, path_index } = action.file
        const headers = { 'Content-Type': 'application/json', 'If-Match': revision }
        if (action.kind === 'rename') {
          await api(url, {
            method: 'PATCH',
            body: JSON.stringify({ path, path_index, new_name: newName }),
            headers,
          })
          saved(linked ? sourceMessage('Renamed link to “{{name}}”.', { name: newName }) : sourceMessage(models ? 'Renamed model to “{{name}}”.' : 'Renamed file to “{{name}}”.', { name: newName }))
        } else {
          await api(url, { method: 'DELETE', body: JSON.stringify({ path, path_index }), headers })
          saved(linked ? sourceMessage('Unlinked “{{name}}”.', { name: original }) : sourceMessage('Deleted “{{name}}”.', { name: original }))
        }
      }
    } catch (e) {
      setError(message(e))
    } finally {
      setBusy(false)
    }
  }

  const invalid =
    (action.kind === 'upload' && (!files.length || (models && !folder))) ||
    (action.kind === 'rename' && (!newName || newName === original))

  return (
    <Modal title={title} close={dismiss}>
      <form className="modal-body model-action-form" onSubmit={submit}>
        <fieldset className="form-fields" disabled={busy}>
          {action.kind === 'upload' ? (
            <>
              <ModelFolderTree url={url} revision={revision} models={models} value={folder} onChange={setFolder} />
              {files.length > 0 && (
                <ul className="model-upload-queue" aria-label={t(models ? 'Pending upload model' : 'Files to upload')}>
                  {files.map((file, index) => (
                    <li key={index + '/' + file.name}>
                      <FileBox size={16} />
                      <span title={file.name}>{file.name}</span>
                      <small>{modelSize(file.size)}</small>
                      <button
                        className="icon-button"
                        type="button"
                        aria-label={t('Remove ') + file.name}
                        onClick={() => {
                          setFiles((pending) => pending.filter((_, i) => i !== index))
                          setError('')
                        }}
                      ><X size={13} /></button>
                    </li>
                  ))}
                </ul>
              )}
              <label className={'model-file-picker' + (files.length ? ' has-files' : '')}>
                <input
                  type="file"
                  multiple
                  accept={!models ? "image/*,audio/*,video/*,.txt,.md,.docx" : /^tts(\/|$)/i.test(folder) ? modelTypes + ',.json,.txt,.yaml,.yml,.model,.jinja' : modelTypes}
                  aria-label={selectLabel}
                  onChange={(e) => {
                    if (!e.target.files?.length) return
                    const picked = Array.from(e.target.files)
                    setFiles((pending) => [...pending, ...picked])
                    setError('')
                    e.target.value = ''
                  }}
                />
                <Upload size={files.length ? 15 : 24} />
                <strong>{files.length ? t('Add file') : selectLabel}</strong>
              </label>
              {uploaded > 0 && <p className="field-help" role="status">{t('Uploaded')} {uploaded} {t(models ? 'models' : 'files')}</p>}
            </>
          ) : (
            <>
              <p className="prompt-text model-action-path">
                {prompt}
                <strong>
                  {action.file.path}
                  {action.file.path_index !== undefined && action.file.path_index > 0 && t(' (location {{index}})', { index: action.file.path_index + 1 })}
                </strong>
              </p>
              {action.kind === 'rename' && (
                <label className="field">
                  <span className="field-label">{linked ? t('New link name') : t('New filename')}</span>
                  <input
                    ref={filenameInput}
                    aria-label={linked ? t('New link name') : t('New filename')}
                    spellCheck={false}
                    value={name}
                    onChange={(e) => setName(e.target.value)}
                    required
                  />
                  {extension && <small className="field-help">{t('Extension is')} {extension}{t(', optional.')}</small>}
                </label>
              )}
            </>
          )}
        </fieldset>
        {error && (
          <p className="inline-message bad" role="alert">
            {localizeMessage(error, t)}
          </p>
        )}
        <div className="actions end wrap">
          <DialogAction icon={X} className="secondary" disabled={busy} onClick={dismiss}>
            {t('Cancel')}
          </DialogAction>
          <DialogAction
            icon={{ upload: Upload, rename: Save, delete: linked ? Unlink : Trash2 }[action.kind]}
            type="submit"
            className={action.kind === 'delete' ? 'destructive' : 'primary'}
            busy={busy}
            disabled={invalid}
          >
            {busy
              ? action.kind === 'upload'
                ? t('Uploading…')
                : t('Processing…')
              : action.kind === 'rename'
                ? t('Save')
                : title}
          </DialogAction>
        </div>
      </form>
    </Modal>
  )
}
