import type { ParameterSchema } from './parameterSchema'
import type { Kind } from '../assets/types'
import type { ModelFile, WorkflowFileChoice } from '../models/types'

export type Mode = 't2i' | 'r2i' | 'i2i' | 't2v' | 'i2v' | 'r2v' | 's2v' | 'v2v'
  | 'tts' | 'vc' | 'vd' | 't2m'
export type Capability = 'image.generate' | 'image.edit' | 'video.generate' | 'video.edit'
  | 'audio.generate' | 'audio.clone' | 'audio.design'
export type InputSlot = { kind: Kind; role: string; label: string }

export type WorkflowOption = Pick<Workflow,
  'id' | 'mode' | 'kind' | 'capability' | 'operation' | 'operation_default' | 'operation_label' |
  'family_id' | 'family_name' | 'series_id' | 'model_name' | 'model_parameters' | 'quality' |
  'output_fps' | 'repair_type' | 'max_inputs' | 'input_slots' | 'default_spec' | 'spec_id' |
  'preferred_for_bit' | 'base_workflow_id'
> & { parameter_schema?: { image_scene?: ParameterSchema } }

export type WorkflowMenu = WorkflowOption & {
  variants: { spec_id: string; preferred_for_bit?: number }[]
}

export type WeightChoice = {
  id: string
  precision: string
  weight_ids: string[]
  additional_weight?: boolean
}

export interface Workflow {
  id: string
  mode: Mode
  kind: Kind
  capability: Capability
  operation: string
  operation_default?: boolean
  operation_label: string
  family_id: string
  family_name: string
  series_id: string
  model_name: string
  model_parameters: string
  quality?: string
  output_fps?: number
  repair_type?: string
  multishot?: boolean
  edit_video?: { side: number; short_side?: number; seconds: number; frames?: number }
  base_workflow_id?: string
  graph_id?: string
  preferred_for_bit?: number
  additional_weight?: boolean
  default_spec?: string
  spec_id?: string
  precision?: string
  component_precisions?: boolean
  vram_headroom_gib?: number
  weight_ids?: string[]
  weight_choices?: WeightChoice[]
  weight_files?: Record<string, ModelFile>
  required_plugin?: string
  estimated_vram_gib?: { minimum: number | null; conservative: number }
  input_slots: InputSlot[]
  reference_limits?: Partial<Record<Kind, number>>
  reference_duration?: { min: number; max: number; total: number }
  min_prompt_length?: number
  prompt_required?: boolean
  optional_prompt?: boolean
  placeholder?: string
  documentation?: string
  hint?: string
  parameter_schema: Record<string, ParameterSchema>
  choice_descriptions?: Record<string, Record<string, string>>
  files: ModelFile[]
  optional_models: WorkflowFileChoice[]
  voice_model?: {
    id: string
    value: string
    default: string
    options: {
      value: string
      label: string
      model_parameters: string
      omit_parameters?: string[]
      hint?: string
      directory: string
      policy_ids: string[]
      artifacts: { id: string; name: string; size_bytes: number }[]
      size_bytes?: number
      estimated_vram_gb?: number
      location?: string
      installed?: boolean
    }[]
  }
  name: string
  edit_mp?: number
  min_inputs: number
  max_inputs: number
  parameters: string[]
  defaults: Record<string, string | number>
  frame_rate?: number
  default_clip_frames?: number
  resolution_presets?: { name: string; mp?: number; tier?: string; value?: string; width: number; height: number }[]
}
