import { accepts, choicesFor } from './parameterSchema'
import type { Workflow } from './types'
import { sameModel } from './modelSelection'
import { editDimensions, validEditSize } from './video/scenes'
import { isAudioTextField } from './audio/parameters'

export type ParameterValues = Workflow['defaults']
export type Settings = { workflowId?: string; values: ParameterValues; editing?: boolean }

function compatible(workflow: Workflow, values: ParameterValues) {
  const kept: ParameterValues = {}
  for (const [key, value] of Object.entries(values)) {
    // Reference models determine their own scene, including when reopening a draft.
    if (workflow.mode === 'r2i' && key === 'image_scene') continue
    // Keep authored text in the draft while an audio model hides its field.
    const hiddenText = workflow.kind === 'audio' && isAudioTextField(key) &&
      !workflow.parameters.includes(key) && typeof value === 'string'
    if (hiddenText || accepts(workflow.parameter_schema[key], value)) kept[key] = value
  }
  if (workflow.edit_video && kept.edit_size === 'custom' && (!kept.edit_width || !kept.edit_height)) {
    kept.edit_size = 'maximum'
    delete kept.edit_width
    delete kept.edit_height
  }
  return kept
}

export function settingsFor(workflow: Workflow, variants: { id: string }[], settings: Settings): ParameterValues {
  const current = settings.workflowId === workflow.id
  // Never reset a number while the user is typing in the active form.
  if (current && settings.editing) return settings.values
  const automatic = (workflow.mode === 'r2v' || workflow.repair_type) && variants.some(w => w.id === settings.workflowId)
  return current || automatic ? compatible(workflow, settings.values) : {}
}

export function inheritParameters(
  previous: Workflow, next: Workflow, params: ParameterValues, values: ParameterValues,
  source?: { width: number; height: number },
): ParameterValues {
  const graph = previous.graph_id ?? previous.base_workflow_id
  const sameGraph = previous.operation === next.operation && graph && graph === (next.graph_id ?? next.base_workflow_id)
  const related = sameModel(previous, next) && (
    (previous.operation === next.operation && (previous.quality || previous.repair_type))
    || (previous.mode === 'i2v' && (previous.quality || next.quality)))
  const kept: ParameterValues = {}
  for (const [key, value] of Object.entries(params)) {
    if (sameGraph || related || key === 'negative_prompt' || isAudioTextField(key)) kept[key] = value
  }
  if (next.edit_video && values.edit_size) {
    kept.edit_size = values.edit_size
    if (values.edit_size === 'custom' && source) {
      const max = editDimensions(source.width, source.height, next.edit_video, { edit_size: 'maximum' })
      const size = editDimensions(source.width, source.height, next.edit_video, values)
      if (validEditSize(source, max, size)) {
        kept.edit_width = size.width
        kept.edit_height = size.height
      } else kept.edit_size = 'maximum'
    }
  }
  if (next.mode === 'i2i') {
    for (const key of ['image_scene', 'edit_size', 'expand_direction']) {
      if (choicesFor(next, key)?.includes(String(values[key]))) kept[key] = values[key]
    }
  }
  if (related && !sameGraph) {
    const ratio = previous.resolution_presets?.find(p => values.aspect_ratio
      ? (p.value ?? p.name) === values.aspect_ratio : p.width === values.width && p.height === values.height)
    const preset = next.resolution_presets?.find(p => p.name === ratio?.name && p.tier === (values.resolution ?? ratio?.tier))
    if (preset?.value) {
      kept.aspect_ratio = preset.value
      if (preset.tier) kept.resolution = preset.tier
    } else if (preset && next.parameters.includes('width')) {
      kept.width = preset.width
      kept.height = preset.height
    }
  }
  return compatible(next, kept)
}
