import type { Asset } from '../assets/types'
import type { Capability, Mode } from '../creation/types'
import type { LicenseInfo } from '../licenses/terms'

export type AssetInput = { role: string; asset_id: string }
export interface JobPayload {
  workflow_id: string
  file_paths?: Record<string, string>
  capability: Capability
  operation: string
  prompt: string
  inputs: AssetInput[]
  params: Record<string, string | number>
}

export type JobSummary = Pick<Job, 'id' | 'mode' | 'workflow_id' | 'prompt' | 'status' | 'created_at' | 'updated_at' | 'ended_at' | 'outputs'>

export interface Job {
  operation_label?: string
  model_name?: string
  model_parameters?: string
  precision?: string
  quality?: string
  output_fps?: number
  id: string
  license?: LicenseInfo | null
  instance_id: string | null
  file_paths: Record<string, string>
  workflow_id: string
  mode: Mode
  capability: Capability
  operation: string
  inputs: AssetInput[]
  prompt: string
  params: Record<string, string | number>
  status: 'queued' | 'running' | 'cancelling' | 'cancelled' | 'completed' | 'failed'
  step_progress?: { value: number; max: number }
  error?: string
  created_at: string
  updated_at: string
  ended_at: string | null
  outputs: Asset[]
}
