import { useQueryClient } from '@tanstack/react-query'
import { useUploadAsset } from '../assets/queries'
import { ffmpegQuery, ffmpegSetup } from '../settings/ffmpeg'
import { inputProps } from './parameterSchema'
import { localizeMessage, sourceMessage, useTranslation } from '../../shared/i18n'
import {
  ArrowRight,
  CheckCheck,
  Code2,
  Boxes,
  ChevronDown,
  Clock3,
  FolderOpen,
  Frame,
  Layers,
  PanelsTopLeft,
  SlidersHorizontal,
  Volume2,
  LoaderCircle,
  Settings2,
  ShieldCheck,
  Sparkles,
  WandSparkles,
} from 'lucide-react'
import { lazy, Suspense, useEffect, useRef, useState } from 'react'
import { usePreviewJob, useSubmitJob, validateJob } from '../jobs/queries'
import { LicenseReviewRequired, ModelCompletionRequired, message } from '../../shared/api/client'
import { DialogAction } from '../../shared/ui'
import { LicenseNotice, LicenseReview } from '../licenses/LicenseNotice'
import { reviewKeys, selectionLicense, type LicenseInfo } from '../licenses/terms'
import { kinds, type Kind } from '../assets/types'
import type { Engine } from '../instances/types'
import type { InputSlot } from './types'
import type { JobSummary } from '../jobs/types'
import { readPreference, usePreference, usePreferenceKey, writePreference } from '../../shared/preferences'
import { useWorkflowDetail } from './queries'
import { toolCategory } from './modes'
import { useCreation, type CreationProps } from './useCreation'
import { promptLimit } from './validation'
import { isAudioField, isAudioSetting } from './audio/parameters'
import { EditSize, GenerationSize, imageExample, useEditPreview } from './image/ImageSettings'
import { videoExample } from './video/scenes'
import ClipTiming from './video/ClipTiming'
import VideoSettings, { videoPreview } from './video/VideoSettings'
import ResultPanel, { type ResultTab } from './ResultPanel'
import AudioFields, { AudioContent } from './audio/AudioFields'
import ReferenceMaterials from './video/ReferenceMaterials'
import { referenceRequirements } from './video/references'
import PromptDocuments from './prompt/PromptDocuments'
import MediaInputField from './MediaInputField'
import { MethodSelector, ModelChoices, ModelSelector, OperationSelector } from './ModelSelector'
import ShotEditor from './video/ShotEditor'
import { newShot } from './video/shotPrompt'
import WorkflowFiles from '../models/WorkflowFiles'
import { preferredFileChanges } from '../models/files'
import { fileSetting } from '../models/loader'
import SettingsGroup from './SettingsGroup'
import './creation-layout.css'

const PromptEditor = lazy(() => import('./prompt/PromptEditor'))
const compactLayout = window.matchMedia('(max-width: 960px)')
type Group = 'model' | 'output' | 'advanced' | 'files'

type Props = CreationProps & {
  engine: Engine | null
  openJob: (job: JobSummary) => void
  openJobs: () => void
  setupEnvironment: () => void
  openComponents: () => void
  apiError: string
  ready: boolean
  retry: () => void
}

export default function Create(props: Props) {
  const client = useQueryClient()
  const upload = useUploadAsset()
  const submitJob = useSubmitJob()
  const {
    mode, instance, engine, draft, openJob, notify,
    openJobs, apiError, ready, retry,
  } = props
  const { t, locale } = useTranslation()
  const defaultExpanded = toolCategory(mode) !== 'image' && mode !== 'v2v'
  const [groups, setGroups] = usePreference(usePreferenceKey('create', mode, 'groups'), { model: true, output: true, advanced: defaultExpanded, files: defaultExpanded })
  const {
    assets, detail, loadingSelection, info, selection, chooseModel, files, params, values, setParams, videoSource, videoSize,
    freePrompt, setPrompt, prompt, promptLabel, useShots, shotDraft, changeShots, originalUrl, mediaKinds, inputs, referenceIssue,
    media, mediaSlots, maxReferences, editSlot, setOriginal, addReference, removeReference, changeMaterials,
    formKey, requestBody, validate,
  } = useCreation(props, groups.files)
  const { options, workflow, referenceKinds, modelWorkflows, activeMethod } = selection
  const { changes, hasModelFiles, inventory, resolved, voiceValue, editPath } = files
  const { count: fileCount, vram } = resolved ?? {}
  // A missing speech node does not change the license of the selected package.
  const installed = inventory.workflow
  const licenseSource = voiceValue && !installed?.voice_model?.options.some(option => option.value === voiceValue)
    ? workflow : installed ?? workflow
  const license = licenseSource && resolved && selectionLicense(licenseSource, resolved, voiceValue)
  const [review, setReview] = useState<LicenseInfo>()
  const reviewKey = usePreferenceKey('reviewed-model-licenses')
  const alternative = workflow?.series_id === 'flux-2-klein' && workflow.model_parameters === '9B'
    ? modelWorkflows.find(w => w.series_id === workflow.series_id && w.model_parameters === '4B' &&
        w.operation === workflow.operation && w.default_spec === w.spec_id && w.max_inputs >= inputs.length)
    : undefined
  const switchModel = alternative ? () => chooseModel(alternative.id) : undefined
  const { original, references, materialIds, slotIds } = media
  const freeReferences = mode === 'r2v'
  const editingImage = mode === 'i2i'
  const image = info.kind === 'image'
  const audio = info.kind === 'audio'
  const [mobilePane, setMobilePane] = useState<'settings' | 'result'>('settings')
  const [busy, setBusy] = useState('')
  const [completion, setCompletion] = useState('')
  const [fileMatch, setFileMatch] = useState<{ id: string; message?: string }>()
  const [validation, setValidation] = useState<{ message: string; ok: boolean } | null>(null)
  const mounted = useRef(true)
  const resultPanel = useRef<HTMLElement>(null)
  const fields = useRef<HTMLFieldSetElement>(null)
  useEffect(() => {
    mounted.current = true
    return () => {
      mounted.current = false
    }
  }, [])
  const [resultTab, setResultTab] = usePreference<ResultTab>(usePreferenceKey('create', mode, 'result'), 'preview')
  const [watched, setWatched] = useState<{ id: string; form: string }>()
  const { watched: watchedJob, active: activeJob } = usePreviewJob(mode, instance?.id, watched?.id)
  const max = workflow?.max_inputs || 0
  const usedImages = inputs.map(input => input.asset_id)
  const imageScene = String(values.image_scene ?? 'text')
  const editPreview = useEditPreview(originalUrl, workflow?.edit_mp, values)
  // Retain the finished result until the user edits this creation.
  const previewJob = busy === 'submit' ? undefined : activeJob || (watched?.form === formKey ? watchedJob : undefined)
  const previewId = previewJob?.workflow_id
  const otherPreview = useWorkflowDetail(instance, previewId && previewId !== workflow?.id ? previewId : undefined)
  const previewWorkflow = previewId && previewId !== workflow?.id ? otherPreview.data : workflow
  const previewParams = videoPreview(previewWorkflow, { ...previewWorkflow?.defaults, ...(previewJob?.params || values) })
  useEffect(() => {
    if (options.length && activeJob && activeJob.id !== watched?.id) setWatched({ id: activeJob.id, form: formKey })
  }, [options.length, activeJob?.id, watched?.id, formKey])
  useEffect(() => setValidation(null), [formKey, instance?.id, media])
  useEffect(() => setReview(undefined), [formKey, instance?.id])
  useEffect(() => setCompletion(''), [materialIds])

  const formatMemory = (bytes?: number | null) => bytes == null ? '—'
    : (bytes / 2 ** 30).toLocaleString(locale, { maximumFractionDigits: 1 })

  function groupProps(group: Group) {
    return {
      name: group,
      open: groups[group],
      toggle: () => setGroups(old => ({ ...old, [group]: !old[group] })),
    }
  }

  const modelGroup = groupProps('model')
  const outputGroup = groupProps('output')
  const advancedGroup = groupProps('advanced')
  const filesGroup = groupProps('files')

  function revealGroup(group: Group) {
    setGroups(old => ({ ...old, [group]: true }))
    requestAnimationFrame(() => fields.current?.querySelector(`[data-settings-group="${group}"]`)?.scrollIntoView({ block: 'start' }))
  }

  async function preferFiles() {
    if (!workflow || busy || loadingSelection) return
    setFileMatch(undefined)
    setBusy('files')
    if (!filesGroup.open) revealGroup('files')
    try {
      const target = await inventory.preferred()
      if (!target || !mounted.current) return
      const { changes, unmatched } = preferredFileChanges(target, files.pathEdits)
      const switching = target.id !== workflow.id
      if (switching && !await chooseModel(target.id)) return
      for (const { file, path } of changes) editPath(file.id, fileSetting(file, path))
      const result = switching || changes.length
        ? 'Selected the highest precision files available on this instance.'
        : 'The highest precision files available are already selected.'
      setFileMatch({ id: target.id, message: unmatched ? undefined : result })
    } catch (error) {
      if (mounted.current) notify(message(error))
    } finally {
      setBusy('')
    }
  }

  async function addFiles(files: File[], role: string, kind: Kind = 'image') {
    if (!files.length || !workflow || busy) return
    const accepted = files.filter((file) => !file.type || file.type.startsWith(kind + '/'))
    if (accepted.length !== files.length) notify(sourceMessage('Choose a supported file of this type: {{kind}}.', { kind: kinds[kind] }))
    const isOriginal = role === 'original'
    const available = !image ? Number(!slotIds[role]) : isOriginal ? Number(!original) : maxReferences - references.length
    if (accepted.length > available) {
      notify(!image ? 'One media file can be selected per slot.' : isOriginal ? 'Only one original image can be selected.' : sourceMessage('This model supports up to {{maxReferences}} reference images.', { maxReferences }))
    }
    setBusy(String(role))
    try {
      for (const file of accepted.slice(0, available)) {
        const asset = await upload(file)
        if (asset.kind !== kind) {
          notify(sourceMessage('Choose a supported file of this type: {{kind}}.', { kind: kinds[kind] }))
          continue
        }
        if (!image) editSlot(role, asset.id)
        else if (isOriginal) setOriginal(asset.id)
        else addReference(asset.id)
      }
    } catch (e) {
      notify(message(e))
    } finally {
      setBusy('')
    }
  }
  async function submit(check: boolean, accepted?: LicenseInfo) {
    if (!workflow || !requestBody || !instance || busy || loadingSelection || !license) return
    setValidation(null)
    const issue = validate()
    if (issue) {
      if (issue.group) revealGroup(issue.group)
      setValidation({ message: issue.message, ok: false })
      return
    }
    const invalid = fields.current?.querySelector<HTMLInputElement>('input:invalid')
    if (invalid) {
      revealGroup(invalid.closest('[data-settings-group="output"]') ? 'output' : 'advanced')
      requestAnimationFrame(() => invalid.reportValidity())
      return
    }
    if (accepted) setReview(undefined)
    const data = { ...requestBody, instance_id: instance.id }
    try {
      if (image || info.kind === 'video') {
        setBusy(check ? 'validate' : 'ffmpeg')
        const status = await client.fetchQuery(ffmpegQuery)
        if (!mounted.current) return
        if (ffmpegSetup(status)) {
          props.openComponents()
          return
        }
      }
      if (check) {
        setBusy('validate')
        const result = await validateJob(data)
        const skipped = result.skipped_optional_models
        setValidation({
          message: result.engine_checked
            ? skipped.length
              ? sourceMessage('Generation can start. Selected file not found, skipping {{value1}}.', { value1: skipped.join(', ') })
              : t('Settings passed validation; generation can start.')
            : t('Validation passed. Connect to an instance to check models and generate.'),
          ok: true,
        })
      } else {
        const keys = reviewKeys(accepted ?? license)
        const saved = readPreference<string[]>(reviewKey, [])
        if (!accepted && keys.some(key => !saved.includes(key))) {
          setReview(license)
          return
        }
        if (accepted) writePreference(reviewKey, [...new Set([...saved, ...keys])])
        setResultTab('preview')
        setBusy('submit')
        const job = await submitJob({ ...data, reviewed_licenses: keys })
        if (job.skipped_optional_models?.length) {
          notify(sourceMessage('Task submitted. Selected file not found, skipped {{value1}}.', { value1: job.skipped_optional_models.join(', ') }))
        }
        if (mounted.current) {
          setWatched({ id: job.id, form: formKey })
          if (compactLayout.matches) {
            setMobilePane('result')
            requestAnimationFrame(() => resultPanel.current?.focus({ preventScroll: true }))
          }
        }
      }
    } catch (e) {
      if (e instanceof LicenseReviewRequired) {
        setReview(e.license)
        return
      }
      if (e instanceof ModelCompletionRequired) {
        setMobilePane('settings')
        revealGroup('files')
        setCompletion(e.fileId)
      }
      setValidation({ message: message(e), ok: false })
    } finally {
      setBusy('')
    }
  }
  const sizeAvailable =
    workflow?.parameters.includes('width') && workflow.parameters.includes('height')
  const width = Number(values.width) || 1024
  const height = Number(values.height) || 1024
  const ratios = workflow?.resolution_presets ?? []
  let promptHelp = workflow?.hint && t(workflow.hint)
  if (image && max > 0) {
    promptHelp = editingImage
      ? t('Use <Picture 1> for the original and <Picture 2> for the first reference.')
      : t('Refer to your images in order, starting with <Picture 1>.')
    if (imageScene === 'composition') promptHelp = t('The photo guides the layout and depth. Describe the new scene.')
  }
  let placeholder = t(workflow?.placeholder ?? info.placeholder)
  if (freeReferences && workflow) {
    promptHelp = t('Describe characters, scenes, actions, or sounds using media file numbers.')
    if (workflow.input_slots.every(slot => slot.kind === 'image')) {
      if (workflow.hint) promptHelp = t(workflow.hint)
      placeholder = t('For instance, have the characters in <Picture 1> and <Picture 2> meet at the street corner in <Picture 3>.')
    }
    if (workflow.operation === 'speech_driven') {
      promptHelp = t('Describe the sound or dialogue. Mention the voice to use the recording as a voice sample.')
      placeholder = t('Describe the person’s expression and movement')
    }
    if (workflow.operation === 'voice_reference') {
      promptHelp = t('<Audio 1> provides the voice. Write new dialogue for the character in the description.')
      placeholder = t('For instance, have the character in <Picture 1> look at the camera and say \'Welcome back\' using <Audio 1>\'s voice.')
    }
    if (workflow.operation === 'motion_transfer') {
      promptHelp = t('<Video 1> provides the action; <Picture 1> provides the character appearance.') + (workflow.hint ? ' ' + t(workflow.hint) : '')
      placeholder = t('For instance, have the character in <Picture 1> dance on the beach following the motion in <Video 1>.')
    }
    if (workflow.operation === 'reference_media' && mediaKinds.includes('audio')) {
      promptHelp = t('Refer to the sound as <Audio 1> in your description.')
    }
    if (workflow.operation === 'reference_media' && workflow.hint && mediaKinds.includes('video')) {
      promptHelp += ' ' + t(workflow.hint)
    }
  }
  if (workflow?.operation === 'storyboard') placeholder = t('For instance, start with a distant street view, gradually zoom in on the character, and cut to a close-up.')
  function parametersForExample() {
    if (workflow?.parameters.includes('target')) updateParam('target', 'jacket')
  }
  const library = { notify, maxLength: promptLimit }
  const promptField = workflow && (workflow.prompt_required !== false || workflow.optional_prompt) && (audio ? (
    <div className="field">
      <div className="field-line prompt-heading">
        <label className="field-label" htmlFor="audio-prompt">{t(promptLabel)}</label>
        <div className="prompt-tools">
          <PromptDocuments {...library} value={prompt} onChange={setPrompt} format="txt" />
        </div>
      </div>
      <textarea id="audio-prompt" aria-describedby={promptHelp ? 'audio-prompt-help' : undefined}
        value={prompt} onChange={(e) => setPrompt(e.target.value)} rows={4} maxLength={promptLimit}
        placeholder={placeholder} required />
      {promptHelp && <small className="field-help" id="audio-prompt-help">{promptHelp}</small>}
    </div>
  ) : <Suspense fallback={<p className="field-help">{t('Opening the editor...')}</p>}>
    <PromptEditor
      library={library}
      label={workflow.optional_prompt ? t('Original scene (optional)') : t(promptLabel)}
      placeholder={placeholder}
      help={promptHelp}
      example={image ? t(imageExample(workflow.series_id, imageScene, inputs.length)) :
        videoExample(workflow, mediaKinds, t)}
      onExample={parametersForExample}
      value={prompt}
      onChange={setPrompt}
      disabled={!!busy}
    />
  </Suspense>)
  const parameters = workflow?.parameters ?? []
  const common = parameters.filter(key => image
    ? sizeAvailable && ['width', 'height'].includes(key)
    : !audio && ['width', 'height', 'aspect_ratio', 'resolution', 'frames', 'duration'].includes(key))
  const advanced = parameters.filter((key) => !common.includes(key) && !key.startsWith('shot_time_') && !key.startsWith('expand_')
    && !['image_scene', 'edit_size', 'edit_width', 'edit_height', 'target', 'frame_time'].includes(key) && (!audio || !isAudioField(key)))
  const audioSettings = audio && parameters.some(isAudioSetting)
  const hasOutputSettings = sizeAvailable || editingImage || info.kind === 'video' || audioSettings
  const outputSummary = [
    editingImage && (editPreview ? `${editPreview.width} × ${editPreview.height}` :
      values.edit_size === 'maximum' ? t('Scale to maximum') : t('Keep original size')),
    workflow?.edit_video && (videoSize ? `${videoSize.width} × ${videoSize.height}` :
      values.edit_size === 'maximum' ? t('Scale to maximum') : t('Keep original video size')),
    values.aspect_ratio === 'source' ? t('Follow media') : ratios.find(r => values.aspect_ratio
      ? (r.value ?? r.name) === values.aspect_ratio
      : sizeAvailable && width === r.width && height === r.height)?.name,
    parameters.includes('width') && parameters.includes('height') ? `${width} × ${height}` : '',
    values.duration ? values.duration + t(' sec') : '',
    workflow?.frame_rate && values.frames ? t('About ') + Number((Number(values.frames) / workflow.frame_rate).toFixed(2)) + t(' sec') : '',
    audio && values.speaker,
  ].filter(Boolean).join(' · ')
  const changedDetails = advanced.filter(key => values[key] !== workflow?.parameter_schema[key].default).length
  function updateParam(key: string, value: string | number) {
    setParams({ ...params, [key]: value })
  }
  function renderSlot(slot: InputSlot, index: number) {
    const assetId = slotIds[slot.role]
    return (
      <MediaInputField
        key={slot.role} label={t(slot.label)} kind={slot.kind} roleSlot limit={1}
        firstNumber={info.kind === 'video' && promptField ? mediaSlots.slice(0, index + 1).filter(s => s.kind === slot.kind).length : undefined}
        optional={index >= workflow!.min_inputs}
        ids={assetId ? [assetId] : []}
        assets={assets}
        busy={!!busy} uploading={busy === slot.role}
        onAdd={(id) => editSlot(slot.role, id)} onRemove={() => editSlot(slot.role)}
        onUpload={(files) => void addFiles(files, slot.role, slot.kind)}
      />
    )
  }
  function renderParameter(key: string) {
    if (!workflow) return null
    const labels: Record<string, string> = {
      width: t('Width'),
      height: t('Height'),
      seed: audio ? t('Random ID (-1 for random)') : t('Random seed'),
      steps: t('Sampling steps'),
      cfg: t('Guidance strength'),
      strength: t('Adjustment strength'),
      negative_prompt: t('Content to avoid'),
    }
    const value = values[key] ?? ''
    if (key === 'negative_prompt') {
      if (!advancedGroup.open) return null
      return (
        <Suspense key={workflow.id + key} fallback={<p className="field-help">{t('Opening the editor...')}</p>}>
          <PromptEditor
            library={library}
            label={labels[key]}
            placeholder={t('For instance, blurry backgrounds, extra text...')}
            value={String(value)}
            onChange={(markdown) => updateParam(key, markdown)}
            disabled={!!busy}
          />
        </Suspense>
      )
    }
    const dimension = image && (key === 'width' || key === 'height')
    const rule = workflow.parameter_schema[key]
    const isNumeric = rule.type !== 'string'
    return (
      <label key={key}>
        <span>{labels[key] || key}</span>
        <input
          {...inputProps(rule)}
          value={value}
          onBlur={dimension ? e => {
            if (!isNumeric || !rule.step || !e.target.value) return
            const snapped = rule.min + Math.round((e.target.valueAsNumber - rule.min) / rule.step) * rule.step
            updateParam(key, Math.max(rule.min, Math.min(rule.max ?? Infinity, snapped)))
          } : undefined}
          onChange={(e) => {
            const next = { ...params }
            if (dimension && e.target.value === '') next[key] = ''
            else if (e.target.value === '') delete next[key]
            else next[key] = isNumeric ? Number(e.target.value) : e.target.value
            setParams(next)
          }}
        />
      </label>
    )
  }
  return (
    <div className="creation-page" data-pane={mobilePane}>
      {review && <LicenseReview license={review} onClose={() => setReview(undefined)}
        onAccept={() => void submit(false, review)} onSwitch={switchModel} />}
      <div className="creation-switch" role="group" aria-label={t('Creation view')}>
        <button type="button" aria-pressed={mobilePane === 'settings'} onClick={() => setMobilePane('settings')}>
          <SlidersHorizontal size={16} />{t('Creation settings')}
        </button>
        <button type="button" aria-pressed={mobilePane === 'result' && resultTab === 'preview'}
          onClick={() => { setMobilePane('result'); setResultTab('preview') }}>
          <PanelsTopLeft size={16} />{t('Generation results')}
        </button>
        <button type="button" aria-pressed={mobilePane === 'result' && resultTab === 'works'}
          onClick={() => { setMobilePane('result'); setResultTab('works') }}>
          <Layers size={16} />{t('Works')}
        </button>
        <button type="button" aria-pressed={mobilePane === 'result' && resultTab === 'api'}
          onClick={() => { setMobilePane('result'); setResultTab('api') }}>
          <Code2 size={16} />{t('API')}
        </button>
        <button type="button" className="mobile-history" aria-label={t('Job history')} onClick={openJobs}>
          <Clock3 size={16} />
        </button>
      </div>
      <div className="creation-layout">
        <section className="form-panel" aria-label={t('Creation settings')}>
          <div className="creation-heading">
            <SlidersHorizontal size={18} aria-hidden="true" /><h2>{t('Creation settings')}</h2>
          </div>
          <div className="settings-scroll">
            <fieldset ref={fields} className="form-fields" disabled={!!busy}>
              {workflow && activeMethod && <MethodSelector workflows={options} selected={workflow} method={activeMethod} choose={chooseModel} />}
              {workflow ? (
                <SettingsGroup title={t('Generation model')} summary={workflow && Array.from(new Set([t(workflow.model_name), t(workflow.model_parameters),
                  workflow.quality && t(workflow.quality), workflow.output_fps && workflow.output_fps + ' FPS'])).filter(Boolean).join(' · ')} icon={Boxes}
                  {...modelGroup} tutorial={workflow?.documentation}
                  notice={license && <LicenseNotice variant="model" license={license} onSwitch={switchModel} />}>
                  <ModelSelector workflows={modelWorkflows}
                    selected={workflow} preferredOperation={draft?.operation} choose={chooseModel}
                    voiceOptions={inventory.workflow?.voice_model?.options} chooseVoice={editPath}
                  />
                </SettingsGroup>
              ) : (
                <p className="inline-message" role="status">
                  {localizeMessage(detail.error ? message(detail.error) : apiError, t) || (ready && !options.length ? t('No models available currently.') : t('Reading models...'))}
                  {apiError && (
                    <button className="text-button" onClick={retry}>
                      {t('Retry')}
                    </button>
                  )}
                </p>
              )}
              {workflow && instance && resolved && hasModelFiles && <SettingsGroup title={t('Model files')} icon={FolderOpen}
                notice={workflow.files.length > 0 && <DialogAction type="button" className="text-button prefer-files"
                  icon={WandSparkles} busy={busy === 'files'} disabled={loadingSelection}
                  title={t('Choose the highest precision files on this instance and keep optional models unchanged.')}
                  onClick={() => void preferFiles()}>{t('Best match')}</DialogAction>}
                summary={workflow.voice_model ? t('1 model package')
                  : [workflow.precision, fileCount && t('{{fileCount}} files', { fileCount })].filter(Boolean).join(' · ')} {...filesGroup}>
                {filesGroup.open && <WorkflowFiles
                  key={JSON.stringify([
                    instance.id, instance.url, instance.ssh, instance.scene, instance.directory, workflow.id,
                  ])}
                  instance={instance}
                  workflow={workflow}
                  chooseWorkflow={chooseModel}
                  inventory={inventory}
                  resolved={resolved}
                  match={fileMatch?.id === workflow.id ? fileMatch : undefined}
                  voiceValue={voiceValue}
                  edits={changes}
                  edit={(id, path) => {
                    if (fileMatch?.message) setFileMatch({ id: fileMatch.id })
                    editPath(id, path)
                  }}
                  completion={completion}
                  setCompletion={setCompletion}
                />}
              </SettingsGroup>}
              {!image && !activeMethod && <OperationSelector workflows={options} selected={workflow} choose={chooseModel} />}
              {freeReferences && workflow && instance && <>
                <ReferenceMaterials ids={materialIds} assets={assets} onChange={changeMaterials}
                  allowedKinds={referenceKinds}
                  description={referenceKinds.length > workflow.input_slots.length && workflow.series_id === 'ltx-2.5'
                    ? t('Add up to four pictures, or pair one picture with a video to follow its movements.')
                    : referenceRequirements(workflow, t, locale)}
                  busy={!!busy} onUploading={(uploading) => setBusy(uploading ? 'materials' : '')}
                  notify={notify} />
                {materialIds.length > 0 && referenceIssue && <p className="inline-message" role="status">{referenceIssue}</p>}
              </>}
              {!!mediaSlots.length && <div className={parameters.includes('shot_time_2') ? 'role-inputs timed-images' : 'role-inputs'}>{mediaSlots.map((slot, index) => {
                if (!workflow?.parameters.includes('shot_time_2')) return renderSlot(slot, index)
                if (index > 1 && !slotIds[mediaSlots[index - 1].role] && !slotIds[slot.role]) return null
                const key = 'shot_time_' + (index + 1)
                const rule = workflow.parameter_schema[key]
                const step = rule?.type === 'number' || rule?.type === 'integer' ? rule.step : 0
                const previous = index === 1 ? 0 : Number(values['shot_time_' + index])
                return <div className="storyboard-shot" key={slot.role}>
                  {renderSlot(slot, index)}
                  {index === 0 ? <small>{t('Opening scene · 0 seconds')}</small> : (index === 1 || slotIds[slot.role]) &&
                    <label className="field">{t('Appearance time (seconds)')}
                      <input {...inputProps(rule)} min={Number((previous + step).toFixed(8))}
                        max={Number((Number(values.duration) - step).toFixed(8))} value={values[key]}
                        onChange={e => updateParam(key, e.target.value === '' ? '' : e.target.valueAsNumber)} />
                    </label>}
                </div>
              })}</div>}
              {workflow && parameters.includes('frame_time') &&
                <ClipTiming key={workflow.operation + slotIds.source_video} workflow={workflow}
                  source={assets.find(a => a.id === slotIds.source_video)} values={values}
                  update={changes => setParams({ ...params, ...changes })} />}
              {parameters.includes('target') && <label className="field">
                <span className="field-label">{t('Clothing to change')}</span>
                <input type="text" required placeholder={t('For example, a jacket')} value={values.target}
                  onChange={event => updateParam('target', event.target.value)} />
              </label>}
              {max > 0 && editingImage && (
                <MediaInputField
                  label={t('Original image')} ids={original ? [original] : []} limit={1} firstNumber={1}
                  assets={assets} excludeIds={usedImages} busy={!!busy} uploading={busy === 'original'}
                  onAdd={setOriginal} onRemove={() => setOriginal(undefined)}
                  onUpload={(files) => void addFiles(files, 'original')}
                />
              )}
              {maxReferences > 0 && (
                <MediaInputField
                  label={t(imageScene === 'sketch' ? 'Sketch' : imageScene === 'style' ? 'Style reference' : 'Reference image')}
                  optional={editingImage} ids={references} limit={maxReferences} firstNumber={editingImage ? 2 : 1}
                  assets={assets} excludeIds={usedImages} busy={!!busy} uploading={busy === 'references'}
                  onAdd={addReference} onRemove={removeReference}
                  onUpload={(files) => void addFiles(files, 'references')}
                />
              )}
              {workflow?.multishot && <ModelChoices label={t('Shot planning')} value={useShots ? 'shots' : 'free'}
                options={[{ id: 'free', name: t('Free description') }, { id: 'shots', name: t('Multiple shots') }]}
                choose={id => changeShots({ ...shotDraft, enabled: id === 'shots',
                  shots: shotDraft.shots.length ? shotDraft.shots : [newShot(freePrompt), newShot()] })} />}
              {useShots ? <ShotEditor draft={shotDraft} change={changeShots} /> : promptField}
              {audio && workflow && <AudioContent workflow={workflow} values={values} update={updateParam} />}
              <div className="settings-groups">
                {workflow && hasOutputSettings && <SettingsGroup title={audio ? t('Sound settings') : image ? t('Image settings') : t('Video settings')}
                  summary={outputGroup.open ? undefined : outputSummary} icon={audio ? Volume2 : Frame}
                  {...outputGroup}>
                  {audioSettings && <AudioFields workflow={workflow} values={values} update={updateParam} />}
                  {info.kind === 'video' && <VideoSettings key={workflow.id} source={videoSource} workflow={workflow} values={values}
                    update={changes => setParams({ ...params, ...changes })} />}
                  {editingImage && <EditSize workflow={workflow} values={values} update={updateParam} size={editPreview} />}
                  {sizeAvailable && image && (
                    <div className="field generation-size">
                      <GenerationSize workflow={workflow} values={values}
                        choose={({ width, height }) => setParams({ ...params, width, height })} />
                      <details className="custom-size" open>
                        <summary>{t('Custom size')} <span>{width} × {height}</span><ChevronDown size={14} /></summary>
                        <div className="param-grid">{common.map(renderParameter)}</div>
                      </details>
                    </div>
                  )}
                </SettingsGroup>}
                {workflow && advanced.length > 0 && <SettingsGroup title={t('More settings')} icon={Settings2}
                  summary={changedDetails ? t('Adjusted {{changedDetails}} items', { changedDetails }) : t('Default')}
                  {...advancedGroup}>
                  <div className="param-grid">{advanced.map(renderParameter)}</div>
                </SettingsGroup>}
              </div>
            </fieldset>
          </div>
          <footer className="creation-footer">
            {validation && (
              <div className={'inline-message ' + (validation.ok ? 'good' : 'bad')} role="status">
                {validation.ok && <CheckCheck size={16} />} {localizeMessage(validation.message, t)}
              </div>
            )}
            {(vram || instance) && <div className="creation-memory">
              {vram && <span title={vram.minimum == null ? undefined : t('The lower estimate assumes a quarter of the main model or text encoder stays on the GPU at a time. Actual use depends on image size, video length and memory settings.')}>
                {vram.minimum == null
                  ? t('Estimated VRAM {{value}} GiB', { value: vram.conservative })
                  : t('VRAM estimate (extreme–conservative) {{min}}–{{max}} GiB', { min: vram.minimum, max: vram.conservative })}
              </span>}
              {instance && <span>{engine?.vram_total != null || engine?.vram_free != null
                ? t('ComfyUI · {{total}} GiB total · {{free}} GiB available', {
                  total: formatMemory(engine.vram_total),
                  free: formatMemory(engine.vram_free),
                })
                : t('ComfyUI VRAM unavailable')}</span>}
            </div>}
            {license && <LicenseNotice variant="footer" license={license} onSwitch={switchModel} />}
            <div className="actions">
              {!instance ? (
                <button className="primary" onClick={props.setupEnvironment}>
                  {t('Set up environment')}
                  <ArrowRight size={16} aria-hidden="true" />
                </button>
              ) : <>
                <button
                  className="primary"
                  disabled={!!busy || loadingSelection || !workflow || !!referenceIssue}
                  onClick={() => void submit(false)}
                >
                  {busy === 'submit' || busy === 'ffmpeg' ? <LoaderCircle className="spin" size={16} /> : <Sparkles size={16} />}
                  {t('Generate')}
                </button>
                <button
                  className="secondary"
                  disabled={!!busy || loadingSelection || !workflow || !instance || !!referenceIssue}
                  onClick={() => void submit(true)}
                >
                  <ShieldCheck size={16} />
                  {busy === 'validate' ? t('Checking...') : t('Check settings')}
                </button>
              </>}
            </div>
          </footer>
        </section>
        <ResultPanel panelRef={resultPanel} kind={info.kind} params={!previewJob && (editPreview || videoSize) ? { ...previewParams, ...editPreview, ...videoSize } : previewParams} presets={previewWorkflow?.resolution_presets}
          mode={mode} previewJob={previewJob} submitting={busy === 'submit'}
          requestBody={requestBody}
          tab={resultTab} setTab={setResultTab} openJob={openJob} openJobs={openJobs} />
      </div>
    </div>
  )
}
