import type { AssetInput, JobPayload } from '../jobs/types'
import type { Instance } from '../instances/types'
import type { Workflow } from './types'

export function activeValues(workflow: Workflow, params: Workflow['defaults']) {
  const values: Workflow['defaults'] = {}
  for (const key of workflow.parameters) {
    values[key] = Object.hasOwn(params, key) ? params[key] : workflow.parameter_schema[key].default
  }
  return values
}

export function jobPayload(
  workflow: Workflow, prompt: string, inputs: AssetInput[], values: Workflow['defaults'], filePaths: Instance['file_paths'] = {},
): JobPayload {
  return {
    workflow_id: workflow.id,
    ...(Object.keys(filePaths).length ? { file_paths: filePaths } : {}),
    capability: workflow.capability,
    operation: workflow.operation,
    prompt: workflow.prompt_required === false && !workflow.optional_prompt ? '' : prompt.trim(),
    inputs,
    params: values,
  }
}

export function fileOverrides(workflow: Workflow, edits: Instance['file_paths'], saved: Instance['file_paths'] = {}) {
  const files = [...workflow.files, ...workflow.optional_models]
  const ids = files.map(file => file.id)
  if (workflow.voice_model) ids.push(workflow.voice_model.id)
  return Object.fromEntries(ids.filter(id => id in edits && edits[id] !== (saved[id] || '')).map(id => [id, edits[id]]))
}
