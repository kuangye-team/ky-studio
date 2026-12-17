import cues from '../../../../shared/business/locales/video.json' with { type: 'json' }
import type { Asset } from '../assets/types'
import type { WorkflowOption } from './types'

// A series can contain several named models with different capabilities.
export function sameModel(a: WorkflowOption, b: WorkflowOption) {
  return a.mode === b.mode && a.family_id === b.family_id && a.series_id === b.series_id
    && a.model_name === b.model_name
}

export function modelOptions(workflows: WorkflowOption[], selected?: WorkflowOption) {
  const model = selected ? workflows.filter(w => sameModel(w, selected)) : []
  const version = model.filter(w => w.model_parameters === selected?.model_parameters)
  const recipes = version.filter(w => w.operation === selected?.operation)
  return { model, version, recipes }
}

// Different sizes of one model may support disjoint operations.
export function sizeOptions(model: WorkflowOption[], size: string, operation: string) {
  const versions = model.filter(w => w.model_parameters === size)
  const matching = versions.filter(w => w.operation === operation)
  return matching.length ? matching : versions
}

export function methodWorkflows(workflows: WorkflowOption[], mode: WorkflowOption['mode'], method: string) {
  return workflows.filter(w => {
    if (w.mode !== mode) return false
    if (mode !== 'i2i') return w.operation === method
    const scene = w.parameter_schema?.image_scene
    return scene?.type === 'string' && scene.choices?.includes(method)
  })
}

// Keep the current model and size when they support the new method.
export function methodCandidates(workflows: WorkflowOption[], selected: WorkflowOption, method: string) {
  const available = methodWorkflows(workflows, selected.mode, method)
  const { model, version } = modelOptions(available, selected)
  return version.length ? version : model.length ? model : available
}

const defocus = new RegExp(cues.defocus, 'i')
const motion = new RegExp(cues.motion, 'i')
const voice = new RegExp(cues.voice, 'i')
const recording = new RegExp(cues.recording, 'i')

export function automaticRecipe(selected: WorkflowOption, variants: WorkflowOption[], kinds: Asset['kind'][], prompt: string, intent?: string) {
  const find = (matches: (w: WorkflowOption) => boolean) => {
    const available = variants.filter(matches)
    return available.find(w => w.spec_id === selected.spec_id)
      ?? available.find(w => w.spec_id === w.default_spec) ?? selected
  }
  if (selected.repair_type) {
    const repair = defocus.test(prompt) ? 'Out of focus' : 'Damaged footage'
    return find(w => w.repair_type === repair)
  }
  if (selected.mode !== 'r2v') return selected
  const has = (op: string) => variants.some(w => w.operation === op)
  const pick = (op: string) => find(w => w.operation === op)
  if (has('speech_driven') && has('voice_reference')) {
    const sample = voice.test(prompt) || (intent === 'voice_reference' && !recording.test(prompt))
    return pick(sample ? 'voice_reference' : 'speech_driven')
  }
  if (has('reference_media') && has('motion_transfer')) {
    const mixed = variants.find(w => w.operation === 'reference_media')!
    const needsMotion = !mixed.input_slots.some(s => s.kind === 'video')
    const pair = kinds.length === 2 && kinds.includes('video') && kinds.includes('image')
    if ((needsMotion && kinds.includes('video')) || (pair && (motion.test(prompt) || intent === 'motion_transfer'))) {
      return pick('motion_transfer')
    }
    return pick('reference_media')
  }
  return selected
}
