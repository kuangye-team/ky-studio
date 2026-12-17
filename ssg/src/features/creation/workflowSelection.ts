import { creationOperations, defaultWorkflow } from './modes'
import type { Asset } from '../assets/types'
import type { Mode, Workflow, WorkflowMenu, WorkflowOption } from './types'
import { automaticRecipe, methodWorkflows, modelOptions } from './modelSelection'
import type { Settings } from './parameterPolicy'

type ModelPreference = { workflow_id?: string; operation?: string; params?: Workflow['defaults'] }

// Keep the full template and draft intact when a voice package hides a control.
export function selectVoiceVersion(workflow: Workflow, version?: string): Workflow {
  const voice = workflow.voice_model
  if (!voice) return workflow
  const choice = voice.options.find(option => option.value === (version ?? voice.value))
  if (!choice) return workflow
  return {
    ...workflow,
    voice_model: { ...voice, value: choice.value },
    model_parameters: choice.model_parameters,
    hint: choice.hint ?? workflow.hint,
    parameters: workflow.parameters.filter(key => !choice.omit_parameters?.includes(key)),
  }
}

export function initialSelection(draft: ModelPreference | undefined, remembered: ModelPreference) {
  const useRemembered = !draft?.operation || draft.operation === remembered.operation
  const selected = draft?.workflow_id ?? (useRemembered ? remembered.workflow_id : undefined)
  const settings: Settings = {
    workflowId: selected,
    values: draft?.params ?? (selected === remembered.workflow_id ? remembered.params : undefined) ?? {},
  }
  return { selected, settings }
}

type SelectionContext = {
  mode: Mode
  selected?: string
  settings?: Settings
  intent?: string
  materials: Asset[]
  prompt: string
}

// Keep parameter schemas and file manifests out of the model picker.
export function expandMenu(rows: WorkflowMenu[]): WorkflowOption[] {
  return rows.flatMap<WorkflowOption>(({ variants, ...row }) => variants.length
    ? variants.map(variant => ({
        ...row, ...variant, id: row.id + '@' + variant.spec_id, base_workflow_id: row.id,
        operation_default: row.operation_default && variant.spec_id === row.default_spec,
      }))
    : [row])
}

export function selectWorkflow(workflows: WorkflowOption[], context: SelectionContext) {
  const { mode, selected, intent, materials, prompt } = context
  const operations = creationOperations[mode]
  const options = workflows.filter(w => w.mode === mode && (!operations || operations.includes(w.operation)))
  const picked = options.find(w => w.id === selected)
    ?? (intent ? defaultWorkflow(options, intent) : undefined)
    ?? defaultWorkflow(options, operations?.[0] ?? 'edit_video')
    ?? defaultWorkflow(options)
  const variants = modelOptions(options, picked).version
  const workflow = picked && automaticRecipe(picked, variants, materials.map(a => a.kind), prompt, intent)
  const referenceKinds = [...new Set(variants.flatMap(w => w.input_slots.map(s => s.kind)))]
  const scene = workflow?.parameter_schema?.image_scene
  const requested = context.settings?.workflowId === workflow?.id ? context.settings?.values.image_scene : undefined
  const activeMethod = mode === 'i2i' && scene?.type === 'string'
    ? typeof requested === 'string' && scene.choices?.includes(requested) ? requested : scene.default
    : mode === 'i2v' || mode === 'v2v' || mode === 'tts' ? workflow?.operation : undefined
  const modelWorkflows = activeMethod ? methodWorkflows(options, mode, activeMethod) : options
  return { workflow, variants, options, modelWorkflows, referenceKinds, activeMethod }
}
