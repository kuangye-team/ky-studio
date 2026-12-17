import { useFileChecks, type useWorkflowFiles } from './queries'
import { localizeMessage, type Translate, useTranslation } from '../../shared/i18n'
import { CheckCheck, LoaderCircle, RefreshCw, ScanSearch } from 'lucide-react'
import { fileSetting } from './loader'
import type { Instance } from '../instances/types'
import type { Workflow, WeightChoice } from '../creation/types'
import type { WorkflowFileChoice } from './types'
import { Select } from '../../shared/ui'
import { modelSize } from '../../shared/utils/format'
import { fileBytes, fileStatus, requiredFileStatus, selectedPath, type resolveModelFiles } from './files'
import WorkflowModelCompletion from './WorkflowModelCompletion'
import VoiceModelFiles from './VoiceModelFiles'

type FilePaths = Record<string, string>

function fileOptions(file: WorkflowFileChoice, path: string, t: Translate, workflow?: WeightChoice) {
  const recommended = new Set(file.recommendations)
  const installed = new Set(file.options)
  const paths = new Set([...recommended, ...installed])
  if (path) paths.add(path)
  return Array.from(paths, value => {
    const precision = workflow?.precision ?? (file.precisions ? file.precisions[value] : file.precision)
    const bytes = fileBytes(file, value)
    const status = fileStatus(file, value)
    const group = workflow?.additional_weight || file.additional_paths?.includes(value) ? t('More GGUF weights')
      : recommended.has(value) ? t('Recommended Models')
      : installed.has(value) ? t('Already Available in Instance') : t('Currently Selected')
    return {
      value, group, file, workflow,
      label: <span className="model-file-option">
        <span>{precision && <b>{precision} </b>}
          {bytes == null ? t('Size unavailable') : modelSize(bytes)}
        </span>
        <span>{value}</span>
      </span>,
      note: !recommended.has(value) ? undefined : status === 'available' ? t('Available')
        : status === 'missing' ? t('Needs Completion') : t('Model readiness unconfirmed for now.'),
    }
  })
}

export default function WorkflowFiles({
  instance,
  workflow,
  chooseWorkflow,
  edits,
  edit,
  completion,
  setCompletion,
  inventory,
  resolved,
  match,
  voiceValue,
}: {
  instance: Instance
  workflow: Workflow
  chooseWorkflow: (id: string) => Promise<boolean>
  edits: FilePaths
  edit: (id: string, path: string) => void
  completion: string
  setCompletion: (id: string) => void
  inventory: ReturnType<typeof useWorkflowFiles>
  resolved: ReturnType<typeof resolveModelFiles>
  match?: { message?: string }
  voiceValue?: string
}) {
  const { t } = useTranslation()
  const { loading, error, refresh } = inventory
  const current = inventory.workflow || workflow
  const voice = current.voice_model
  const { required, files, paths } = resolved
  const { checks, check, reset } = useFileChecks(instance, workflow, files, paths)
  const showMatch = !!match && !loading && !error
  const rows = required.map(file => {
    const path = paths[file.id]
    const row = checks[file.id]
    return { file, path, row, ...requiredFileStatus(file, path, showMatch, row?.result) }
  })
  const missing = rows.filter(row => row.status === 'missing').length

  function choices(file: WorkflowFileChoice) {
    const index = current.weight_ids?.indexOf(file.id) ?? -1
    if (index < 0 || !current.weight_choices?.length) return fileOptions(file, paths[file.id], t)
    // Paired models share one precision. Match the same stage across all variants.
    return current.weight_choices.flatMap(choice => {
      const id = choice.weight_ids[index]
      const model = id === file.id ? file : current.weight_files?.[id]
      if (!model) return []
      const path = selectedPath(model, edits)
      const options = fileOptions(model, path, t, choice)
      return current.component_precisions ? options.filter(option => option.value === path) : options
    }).sort((a, b) => Number(!!b.note) - Number(!!a.note))
  }

  function choose(file: WorkflowFileChoice, path: string) {
    edit(file.id, fileSetting(file, path))
  }

  function select(file: WorkflowFileChoice, path: string) {
    if (!("companion_of" in file)) choose(file, path)
    if (fileStatus(file, path) === 'missing') {
      setCompletion(file.id)
    }
  }

  function completed(fileId: string, path: string) {
    const file = files.find((item) => item.id === fileId)
    if (!file) return
    if (paths[fileId] !== path) choose(file, path)
    refresh()
    void check(file, path)
  }

  function checkButton(file: WorkflowFileChoice, path: string, row: { pending: boolean }) {
    return <button
      type="button"
      className="check-file"
      aria-label={t('Check {{label}}', { label: t(file.label) })}
      disabled={!path || row?.pending || loading}
      onClick={() => void check(file, path)}
    >
      {row?.pending ? <LoaderCircle size={14} className="spin" /> : <ScanSearch size={14} />}
      {row?.pending ? t('Checking…') : t('Check')}
    </button>
  }

  return (
    <section className="workflow-files" aria-label={t('Model files')}>
      {loading && <p className="field-help" role="status">{t('Searching for model files…')}</p>}
      {showMatch && missing > 0 && (
        <p className="file-match" role="status">{t('Missing model files ({{fileCount}})', { fileCount: missing })}</p>
      )}
      {showMatch && match.message && rows.every(row => row.status === 'available') && (
        <p className="file-match" role="status"><CheckCheck size={15} aria-hidden="true" />{t(match.message)}</p>
      )}
      <fieldset className="form-fields" disabled={loading}>
        {voice && <VoiceModelFiles instance={instance} workflow={workflow} options={voice.options} value={voiceValue || voice.default}
          choose={version => edit(voice.id, version)}
          refresh={refresh} open={completion === voice.id} setOpen={open => setCompletion(open ? voice.id : '')} />}
        {rows.map(({ file, path, row, status, offerCompletion }) => {
          const result = row?.result
          const label = file.directory === 'loras' ? t('{{label}} (LoRA)', { label: t(file.label) }) : t(file.label)
          const plugin = file.plugins?.[path] ?? (current.weight_ids?.[0] === file.id ? current.required_plugin : undefined)
          const options = choices(file)
          return (
            <div className="model-file" key={file.id}>
              <div className="file-label">
                <span>{label}</span>
                <small className="file-category">models/{file.directory}</small>
              </div>
              <div className="path-control">
                <Select
                  fitToSpace
                  label={label + t(' files')}
                  value={path}
                  placeholder={path}
                  options={options}
                  onChange={async value => {
                    const option = options.find(o => o.value === value)!
                    if (option.workflow && option.workflow.id !== workflow.id) {
                      if (!await chooseWorkflow(option.workflow.id)) return
                    }
                    select(option.file, value)
                  }}
                />
                {checkButton(file, path, row)}
              </div>
              {plugin && (
                <small className="field-help">{t('Enable {{plugin}} to use this version.', { plugin })}</small>
              )}
              {(result || offerCompletion) && (
                <p className={'path-result ' + (status === 'available' ? 'found' : 'warning')} role="status">
                  {status === 'missing' ? t('Model file not found under this path,')
                    : result ? localizeMessage(result.message, t) : t('Model readiness unconfirmed for now.')}
                  {offerCompletion && (
                    <button type="button" className="complete-file" onClick={() => setCompletion(file.id)}>
                      {t('Go to Add missing files')}
                    </button>
                  )}
                </p>
              )}
            </div>
          )
        })}
        {current.optional_models.length > 0 && (
          <div className="optional-models">
            <div className="file-heading">
              <h3>{t('Available Models')}</h3>
              <button
                type="button"
                className="text-button"
                aria-label={t('Refresh Available Models')}
                disabled={loading}
                onClick={() => { void reset(); refresh() }}
              >
                <RefreshCw size={13} className={loading ? 'spin' : ''} />{t('Refresh')}
              </button>
            </div>
            {current.optional_models.map((model) => {
              const path = paths[model.id]
              const row = checks[model.id]
              const result = row?.result
              const status = fileStatus(model, path, result)
              const missing = status === 'missing' || status === 'skip'
              return (
                <div className="model-file" key={model.id}>
                  <div className="file-label">
                    <span>{t(model.label)}</span>
                    <small className="file-category">models/{model.directory}</small>
                  </div>
                  <div className="path-control">
                    <Select
                      fitToSpace
                      label={t('{{label}} files', { label: t(model.label) })}
                      value={path}
                      options={[
                        { value: '', label: t('Do not use') },
                        ...fileOptions(model, path, t),
                      ]}
                      onChange={(value) => select(model, value)}
                    />
                    {checkButton(model, path, row)}
                  </div>
                  {path && !loading && !missing && (result || (!error && !row?.pending && status === 'unknown')) && (
                    <p className={'path-result ' + (status === 'available' ? 'found' : 'warning')} role="status">
                      {result ? localizeMessage(result.message, t) : t('Model readiness unconfirmed for now.')}
                    </p>
                  )}
                  {path && !loading && !row?.pending && (!error || result) && missing && (
                    <p className="path-result warning" role="status">
                      {status === 'missing' ? <>{t('Selected file not found,')}<button type="button" className="complete-file"
                        onClick={() => setCompletion(model.id)}>{t('Go to Add missing files')}</button></> : t('Selected file not found; this item will be skipped during generation.')}
                    </p>
                  )}
                  {model.directory === 'loras' && (
                    <small className="field-help">{t('Select a LoRA compatible with the current model.')}</small>
                  )}
                </div>
              )
            })}
          </div>
        )}
      </fieldset>
      {error && (
        <p className="inline-message bad" role="alert">
          {localizeMessage(error, t)}
          <button type="button" className="text-button" onClick={() => { void reset(); refresh() }}>
            {t('Search Again')}
          </button>
        </p>
      )}
      {completion && completion !== voice?.id && (!loading || inventory.workflow) && (
        <WorkflowModelCompletion
          instance={instance}
          workflow={{ ...current, files: required }}
          initialFileId={completion}
          paths={paths}
          close={() => setCompletion('')}
          completed={completed}
        />
      )}
    </section>
  )
}
