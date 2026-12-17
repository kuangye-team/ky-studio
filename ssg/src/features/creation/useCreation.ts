import { useEffect, useImperativeHandle, useRef, useState, type Ref } from 'react'
import { modes, promptHint } from './modes'
import { useQueryClient } from '@tanstack/react-query'
import { useAssetsByIds } from '../assets/queries'
import { message } from '../../shared/api/client'
import { useWorkflowDetail, workflowDetail } from './queries'
import type { AssetInput } from '../jobs/types'
import type { Instance } from '../instances/types'
import type { Mode, Workflow, WorkflowOption } from './types'
import { sourceMessage, useTranslation } from '../../shared/i18n'
import { resolveModelFiles } from '../models/files'
import { readPreference, usePreference, usePreferenceKey, writePreference } from '../../shared/preferences'
import { shotPrompt, type ShotDraft } from './video/shotPrompt'
import { useVideoSize } from './video/useVideoSize'
import { editDimensions } from './video/scenes'
import { useWorkflowFiles } from '../models/queries'
import { bindInputs, fitImages, initialMedia, referenceCapacity, visibleSlots } from './inputBinding'
import { inheritParameters, settingsFor, type ParameterValues } from './parameterPolicy'
import { activeValues, fileOverrides, jobPayload } from './payload'
import { validateCreation } from './validation'
import { initialSelection, selectVoiceVersion, selectWorkflow } from './workflowSelection'

export interface Draft {
  mode: Mode
  shotDraft?: ShotDraft
  prompt?: string
  inputs?: AssetInput[]
  material_ids?: string[]
  operation?: string
  params?: ParameterValues
  workflow_id?: string
  instance_id?: string
  file_paths?: Instance['file_paths']
}

export interface CreationProps {
  mode: Mode
  instance?: Instance
  draftSnapshot: Ref<Draft>
  workflows: WorkflowOption[]
  draft?: Draft
  notify: (s: string) => void
}

function useCreationFiles(mode: Mode, open: boolean, instance?: Instance, workflow?: Workflow, draft?: Draft) {
  const [pathEdits, setPathEdits] = usePreference<Instance['file_paths']>(
    usePreferenceKey('create', mode, 'files', instance?.id ?? ''), {},
    instance && draft?.instance_id === instance.id ? draft.file_paths : undefined,
  )
  const changes = workflow ? fileOverrides(workflow, pathEdits, instance?.file_paths) : {}
  const voice = workflow?.voice_model
  const hasModelFiles = !!(workflow?.files.length || workflow?.optional_models.length || voice)
  const inventory = useWorkflowFiles(instance, hasModelFiles ? workflow?.id : undefined, open || !!voice)
  const voiceValue = voice && ((pathEdits[voice.id] ?? instance?.file_paths[voice.id]) || voice.default)
  const resolved = workflow && resolveModelFiles(workflow, inventory.workflow, changes, voiceValue)

  function editPath(id: string, selection: string) {
    const value = id === voice?.id && selection === voice.default ? '' : selection
    setPathEdits(old => {
      const next = { ...old }
      if (value === (instance?.file_paths[id] || '')) delete next[id]
      else next[id] = value
      return next
    })
  }
  return { pathEdits, changes, hasModelFiles, inventory, resolved, voiceValue, editPath }
}

export function useCreation({ mode, instance, workflows, draft, draftSnapshot, notify }: CreationProps, filesOpen: boolean) {
  const { t, locale } = useTranslation()
  const client = useQueryClient()
  const switchId = useRef(0)
  const [switching, setSwitching] = useState(false)
  const info = modes.find(item => item.id === mode)!
  const preferenceKey = usePreferenceKey('create', mode, 'model')
  const [{ selected, settings }, setSelection] = useState(() => initialSelection(draft, readPreference(preferenceKey, {})))
  const [freePrompt, setPrompt] = usePreference(usePreferenceKey('create', mode, 'prompt'), '', draft?.prompt)
  const [methodDrafts, setMethodDrafts] = usePreference<Record<string, Pick<Draft, 'prompt' | 'workflow_id' | 'params'>>>(
    usePreferenceKey('create', mode, 'methods'), {},
  )
  const emptyShots: ShotDraft = { enabled: false, shots: [], sound: '' }
  const [shotDraft, changeShots] = usePreference(usePreferenceKey('create', mode, 'shots'), emptyShots,
    draft?.shotDraft ?? (draft?.prompt !== undefined ? emptyShots : undefined))
  const [media, setMedia] = useState(() => initialMedia(mode, draft?.inputs, draft?.material_ids))
  const selectedIds = mode === 'r2v' ? media.materialIds
    : info.kind === 'image' ? [media.original ?? '', ...media.references]
    : Object.values(media.slotIds).filter((id): id is string => !!id)
  const selectionAssets = useAssetsByIds(selectedIds)
  const assets = selectionAssets.data
  const materialById = new Map(assets.map(asset => [asset.id, asset]))
  const materials = media.materialIds.flatMap(id => materialById.get(id) ?? [])
  const selection = selectWorkflow(workflows, {
    mode, selected, settings, intent: draft?.operation, materials, prompt: freePrompt,
  })
  const { options, activeMethod } = selection
  const choiceId = selection.workflow?.id
  const detail = useWorkflowDetail(instance, choiceId)
  const template = detail.data
  const params = template ? settingsFor(template, selection.variants, settings) : {}
  const files = useCreationFiles(mode, filesOpen, instance, template, draft)
  const workflow = template && selectVoiceVersion(template, files.voiceValue)
  const promptLabel = promptHint(info, workflow?.operation)
  const useShots = workflow?.multishot && shotDraft.enabled
  const prompt = useShots ? shotPrompt(shotDraft, t) : freePrompt
  const values = workflow ? activeValues(workflow, params) : {}
  const videoSource = useVideoSize(workflow?.edit_video && media.slotIds.source_video
    ? materialById.get(media.slotIds.source_video)?.url : undefined)
  const videoSize = videoSource && workflow?.edit_video && editDimensions(videoSource.width, videoSource.height, workflow.edit_video, values)
  const { inputs, referenceIssue } = workflow ? bindInputs(workflow, media, materials, t, locale) : { inputs: [] }
  const boundMedia = mode === 'r2v' ? materials : inputs.flatMap(i => materialById.get(i.asset_id) ?? [])
  const requestBody = workflow && jobPayload(workflow, prompt, inputs, values, files.changes)
  const formKey = JSON.stringify([workflow?.id, values, prompt, inputs, files.pathEdits])

  useEffect(() => {
    if (template && !selectionAssets.isPending && !detail.isPlaceholderData) writePreference(preferenceKey, { workflow_id: template.id, operation: template.operation, params })
  }, [preferenceKey, template, settings, selectionAssets.isPending, detail.isPlaceholderData])

  useImperativeHandle(draftSnapshot, () => ({
    mode, prompt: freePrompt, shotDraft,
    inputs: workflow ? inputs : draft?.inputs,
    material_ids: mode === 'r2v' ? media.materialIds : undefined,
    workflow_id: workflow?.id ?? selected,
    operation: workflow?.operation ?? draft?.operation,
    params: workflow ? params : settings.values,
    instance_id: instance?.id,
    file_paths: files.pathEdits,
  }))

  function setParams(values: ParameterValues) {
    setSelection({ selected, settings: { workflowId: workflow?.id, values, editing: true } })
  }

  async function chooseModel(id: string, method?: string) {
    if (!workflow || !options.some(w => w.id === id)) return false
    const request = ++switchId.current
    setSwitching(true)
    let next: Workflow
    try {
      next = await client.fetchQuery(workflowDetail(instance, id))
    } catch (error) {
      if (request === switchId.current) notify(message(error))
      return false
    } finally {
      if (request === switchId.current) setSwitching(false)
    }
    if (request !== switchId.current) return false
    // Frame layouts share the same video description.
    if (mode !== 'i2v' && activeMethod && method && activeMethod !== method) {
      // Speech and effects use separate models. Image and video edits keep compatible settings across methods.
      const current = workflow.kind === 'audio' ? { workflow_id: workflow.id, params } : {}
      const saved = methodDrafts[method]
      setMethodDrafts(old => ({ ...old, [activeMethod]: { prompt: freePrompt, ...current } }))
      setPrompt(saved?.prompt ?? '')
      if (saved?.workflow_id && options.some(w => w.id === saved.workflow_id && w.operation === method)) {
        setSelection(initialSelection(saved, {}))
        return true
      }
    }
    if (mode === 'i2i' && method && next.id === workflow.id) {
      setParams({ ...params, image_scene: method })
      return true
    }
    const kept = inheritParameters(workflow, next, params, values, videoSource)
    if (mode === 'i2i' && method) kept.image_scene = method
    setSelection({ selected: next.id, settings: { workflowId: next.id, values: kept } })
    if (next.kind === 'image') setMedia(old => fitImages(old, next))
    return true
  }

  function editSlot(role: string, id?: string) {
    if (role === 'source_video' && values.edit_size === 'custom') {
      setParams({ ...params, edit_size: 'original', edit_width: 0, edit_height: 0 })
    }
    setMedia(old => ({ ...old, slotIds: { ...old.slotIds, [role]: id } }))
  }

  function validate() {
    if (workflow && requestBody) return validateCreation(workflow, requestBody, {
      media: boundMedia, referenceIssue, shots: useShots ? shotDraft : undefined,
      videoSource, audioHint: promptLabel,
    }, t, sourceMessage)
  }

  return {
    assets, detail, loadingSelection: switching || selectionAssets.isPending || detail.isPlaceholderData,
    info, selection: { ...selection, workflow }, chooseModel, files, params, values, setParams, videoSource, videoSize,
    freePrompt, setPrompt, prompt, promptLabel, useShots, shotDraft, changeShots,
    media, inputs, referenceIssue, editSlot,
    originalUrl: media.original ? materialById.get(media.original)?.url : undefined,
    mediaKinds: boundMedia.map(asset => asset.kind),
    mediaSlots: visibleSlots(workflow),
    maxReferences: referenceCapacity(workflow),
    setOriginal: (original?: string) => setMedia(old => ({ ...old, original })),
    addReference: (id: string) => setMedia(old => ({ ...old, references: [...old.references, id] })),
    removeReference: (id: string) => setMedia(old => ({ ...old, references: old.references.filter(v => v !== id) })),
    changeMaterials: (materialIds: string[]) => setMedia(old => ({ ...old, materialIds })),
    formKey, requestBody, validate,
  }
}
