import rules from '../../../../shared/licenses.json' with { type: 'json' }
import type { Workflow } from '../creation/types'
import type { VoiceModelPackage, WorkflowFileChoice } from '../models/types'
import type { resolveModelFiles } from '../models/files'

const priority = { restricted: 0, unknown: 1, conditional: 2, allowed: 3 }
export type LicensePolicy = {
  id: string
  name: string
  version: string
  reviewed: string
  status: keyof typeof priority
  summary: string
  model: string
  output: string
  hosting: string
  url: string
  regions?: string[]
  attribution?: string
  disclosure?: string
}

type Component = { name: string; policy_ids: string[] }
export type LicenseInfo = {
  review_keys?: string[]
  status: LicensePolicy['status']
  policies: LicensePolicy[]
  model_name: string
  model_parameters: string
  components: Component[]
}

const policies = rules.policies as Record<string, Omit<LicensePolicy, 'id'>>
function summarize(workflow: Workflow, components: Component[]): LicenseInfo {
  const ids = new Set(components.flatMap(file => file.policy_ids))
  if (!ids.size) ids.add('unknown')
  const terms = [...ids].map(key => {
    const id = Object.hasOwn(policies, key) ? key : 'unknown'
    return { id, ...policies[id] }
  }).sort((a, b) => priority[a.status] - priority[b.status])
  return {
    model_name: workflow.model_name, model_parameters: workflow.model_parameters,
    status: terms[0].status, policies: terms, components,
  }
}

function basename(path: string) {
  return path.split(/[\\/]/).at(-1) || path
}

function component(file: WorkflowFileChoice, path: string): Component {
  const name = basename(path)
  const terms = file.license_names
  const ids = terms && Object.hasOwn(terms, name) ? terms[name] : ['unknown']
  const policy_ids = file.unverified_paths?.includes(path) ? [...new Set([...ids, 'unknown'])] : ids
  return { name, policy_ids }
}

function voiceLicense(workflow: Workflow, version: string, components: Component[]) {
  const choice = workflow.voice_model?.options.find(o => o.value === version)
  components.push({ name: basename(choice?.directory ?? workflow.model_name), policy_ids: choice?.policy_ids ?? ['unknown'] })
  return summarize({ ...workflow, model_parameters: choice?.model_parameters ?? workflow.model_parameters }, components)
}

export function fileLicense(file: WorkflowFileChoice | VoiceModelPackage, path: string, workflow: Workflow) {
  if ('voice_version' in file) return voiceLicense(workflow, file.voice_version, [])
  return summarize(workflow, [component(file, path)])
}

export function selectionLicense(workflow: Workflow, resolved: ReturnType<typeof resolveModelFiles>, voiceValue?: string) {
  const components = resolved.active.map(file => component(file, resolved.paths[file.id]))
  if (workflow.voice_model) return voiceLicense(workflow, voiceValue ?? workflow.voice_model.value, components)
  return summarize(workflow, components)
}

// One review covers the same terms across precisions and mirrors. Unknown files are reviewed individually.
export function reviewKeys(license: LicenseInfo) {
  if (license.review_keys) return license.review_keys
  return license.policies.flatMap(policy => {
    if (policy.status === 'allowed') return []
    const key = policy.id + '@' + policy.version
    if (policy.status !== 'unknown') return [key]
    const files = license.components.filter(f => f.policy_ids.includes(policy.id))
    return files.length ? files.map(f => key + ':' + f.name) : [key]
  })
}
