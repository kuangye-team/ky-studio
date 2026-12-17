import capabilities from '../../../../shared/business/capabilities.json'
import { kinds, type Kind } from '../assets/types'
import type { Mode, Capability, WorkflowOption } from './types'

export function defaultWeights(w: WorkflowOption) {
  return w.spec_id === w.default_spec
}

// A preference for one operation must never switch a different operation to that model.
export function defaultWorkflow(options: WorkflowOption[], operation?: string) {
  const first = options.find(w => (!operation || w.operation === operation) && defaultWeights(w))
  return first && (options.find(w => w.operation === first.operation && w.operation_default) ?? first)
}

export const allModes = capabilities as {
  id: Mode
  kind: Kind
  capability: Capability
  title: string
  description: string
  hint: string
  operation_hints?: Record<string, string>
  placeholder: string
  operations: Partial<Record<string, string>>
}[]

export function promptHint(mode: typeof allModes[number], operation?: string) {
  return (operation && mode.operation_hints?.[operation]) || mode.hint
}

export function isCreationMode(mode: Mode) {
  return mode !== 's2v'
}

export const modes = allModes.filter(mode => isCreationMode(mode.id))
// The creation form can offer a subset of the API operations, in display order.
export const creationOperations: Partial<Record<Mode, string[]>> = {
  i2v: ['first_last_frame', 'first_frame', 'last_frame'],
}
export const toolCategories = [
  { id: 'image', label: kinds.image, title: 'Image Tools' },
  { id: 'video', label: kinds.video, title: 'Video Tools' },
  { id: 'audio', label: kinds.audio, title: 'Audio Tools' },
] as const
export type ToolCategory = typeof toolCategories[number]['id']
export const firstMode: Record<ToolCategory, Mode> = { image: 't2i', video: 't2v', audio: 'tts' }
export function toolCategory(id: Mode): ToolCategory {
  return allModes.find(mode => mode.id === id)!.kind
}
