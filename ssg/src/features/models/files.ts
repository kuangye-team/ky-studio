import type { DownloadDetails, ModelFile, WorkflowFileChoice } from './types'
import type { Workflow } from '../creation/types'

export type Mirror = { name: string; base: string }
export const hfMirror = { name: 'HF Mirror', base: 'https://hf-mirror.com' }
type DownloadSource = DownloadDetails['download_urls'][number] & { mirrorBase?: string; originalUrl?: string }

export function normalizeMirror(address: string) {
  const base = address.trim()
  if (!/^https?:\/\/[^/]/i.test(base) || /[\\\s?#]/.test(base) || base.length > 16384) return
  try {
    const mirror = new URL(base)
    if (mirror.username || mirror.password || mirror.port === '0') return
    return mirror.href.replace(/\/+$/, '')
  } catch {
    return
  }
}

export function mirrorName(base: string) {
  if (base === hfMirror.base) return hfMirror.name
  const url = new URL(base)
  return url.host + (url.pathname === '/' ? '' : url.pathname)
}

// The API reconstructs each link from its original catalog entry.
export function mirrorPreview(address: string, fileUrl: string) {
  const base = normalizeMirror(address)
  if (!base || !/^https?:\/\/(?:huggingface\.co|hf\.co)\//i.test(fileUrl)) return
  const file = new URL(fileUrl)
  const result = base + file.pathname + file.search
  if (result.length <= 16384) return result
}

export function downloadSources(sources: DownloadDetails['download_urls'], mirrors: Mirror[]): DownloadSource[] {
  const choices: DownloadSource[] = [...sources]
  for (const mirror of mirrors) {
    for (const source of sources) {
      const url = mirrorPreview(mirror.base, source.url)
      if (url && !choices.some(choice => choice.url === url)) {
        choices.push({ ...source, label: mirror.name, url, mirrorBase: mirror.base, originalUrl: source.url })
      }
    }
  }
  return choices
}

export function automaticDownload(sources: DownloadSource[]) {
  if (!sources.length) return
  // The instance gets catalog links from the API. Only send the applicable mirror bases.
  const bases = new Set<string>()
  for (const source of sources) {
    if (source.mirrorBase) bases.add(source.mirrorBase)
  }
  return { automatic: true, mirror_bases: [...bases] }
}

export function selectedPath(file: WorkflowFileChoice, edits: Record<string, string>) {
  const draft = edits[file.id]
  return draft === undefined ? file.path : draft.replace(/^\.\//, '') || file.automatic_path || ''
}

// The server reports null when it could not read a directory. An empty menu
// alone cannot distinguish a failed lookup from a confirmed missing file.
export type FileCheck = {
  exists: boolean | null
  file?: Pick<WorkflowFileChoice, 'selected_recommendation'>
}

export function fileStatus(file: WorkflowFileChoice, path: string, check?: FileCheck) {
  if (!path) return 'disabled'
  const exists = check ? check.exists
    : file.path === path || file.exists === null ? file.exists : file.options.includes(path)
  if (exists == null) return 'unknown'
  if (exists) return 'available'
  if (file.selected_recommendation === undefined) return 'missing'
  const recommended = check?.file?.selected_recommendation
    ?? (path === file.path ? file.selected_recommendation : file.recommendations.includes(path))
  return recommended ? 'missing' : 'skip'
}

export function requiredFileStatus(file: ModelFile, path: string, matched: boolean, check?: FileCheck) {
  const status = fileStatus(file, path, check)
  // An unreadable folder can still be inspected from the completion panel.
  const offerCompletion = status === 'missing' ? matched || !!check : matched && status === 'unknown'
  return { status, offerCompletion }
}

function installed(file: ModelFile, path: string) {
  const companion = file.companions?.[path]
  return fileStatus(file, path) === 'available' && (!companion || companion.exists === true)
}

// A multi-stage model must have every weight installed at the same precision.
export function preferredWorkflowId(workflow: Workflow) {
  const files = new Map(workflow.files.map(file => [file.id, file]))
  let best = workflow.id
  let highest = 0
  for (const choice of workflow.weight_choices ?? []) {
    const weights = choice.weight_ids.map(id => files.get(id) ?? workflow.weight_files?.[id])
    const bit = weights[0]?.bit
    if (!bit || !weights.every(file => file?.bit === bit && installed(file, file.automatic_path))) continue
    if (bit > highest || (bit === highest && choice.id === workflow.id)) {
      best = choice.id
      highest = bit
    }
  }
  return best
}

// Only catalog matches are interchangeable. A loader may list unrelated files too.
function preferredPath(file: ModelFile, current: string) {
  if (!file.bits) {
    if (installed(file, current)) return current
    return installed(file, file.automatic_path) ? file.automatic_path : undefined
  }
  let best = file.bits[current] && installed(file, current) ? current : undefined
  for (const path of file.recommendations) {
    if (file.bits[path] > (best ? file.bits[best] : 0) && installed(file, path)) best = path
  }
  return best
}

export function preferredFileChanges(workflow: Workflow, edits: Record<string, string>) {
  const changes: { file: ModelFile; path: string }[] = []
  let unmatched = 0
  for (const file of workflow.files) {
    if (file.companion_of) continue
    const current = selectedPath(file, edits)
    const path = preferredPath(file, current)
    if (!path) unmatched++
    else if (path !== current) changes.push({ file, path })
  }
  return { changes, unmatched }
}

function requiredFiles(workflow: Workflow, edits: Record<string, string>) {
  return workflow.files.filter(file => !file.companion_of).flatMap(file => {
    const companion = file.companions?.[selectedPath(file, edits)]
    return companion ? [file, companion] : [file]
  })
}

export function fileBytes(file: WorkflowFileChoice, path: string) {
  return file.sizes?.[path] ?? (path === file.path ? file.size_bytes : undefined)
}

export function resolveModelFiles(
  workflow: Workflow,
  inventory: Workflow | undefined,
  edits: Record<string, string>,
  voiceValue?: string,
) {
  const current = inventory ?? workflow
  const required = requiredFiles(current, edits)
  const files = [...required, ...current.optional_models]
  const paths = Object.fromEntries(files.map(file => [file.id, selectedPath(file, edits)]))
  const count = files.length + Number(!!current.voice_model)
  const vram = !Object.keys(edits).length && !workflow.voice_model && current.estimated_vram_gib
    ? current.estimated_vram_gib : estimatedVram(workflow, files, paths, voiceValue)
  const active = files.filter(file => paths[file.id] && (
    file.selected_recommendation === undefined || fileStatus(file, paths[file.id]) !== 'skip'
  ))
  return { required, files, paths, count, vram, active }
}

function estimatedVram(
  workflow: Workflow, files: WorkflowFileChoice[], paths: Record<string, string>, voiceValue?: string,
) {
  if (workflow.voice_model) {
    const conservative = workflow.voice_model.options.find(option => option.value === voiceValue)?.estimated_vram_gb
    return conservative == null ? undefined : { minimum: undefined, conservative }
  }
  const headroom = workflow.vram_headroom_gib
  if (headroom == null) return

  const seen = new Set<string>()
  let main = 0
  let other = 0
  let stage = 0
  let adapters = 0
  for (const file of files) {
    const path = paths[file.id]
    const key = file.directory + '/' + path
    if (!path || seen.has(key)) continue
    seen.add(key)
    const bytes = fileBytes(file, path)
    if (bytes == null || bytes <= 0) return
    const size = bytes / 2 ** 30
    if (workflow.weight_ids?.includes(file.id)) {
      main = Math.max(main, size)
    } else {
      other += size
      if (file.directory === 'loras') adapters += size
      else if (file.directory === 'text_encoders' && !file.companion_of) {
        const companion = file.companions?.[path]
        const projectorBytes = companion ? fileBytes(companion, companion.path) : 0
        if (projectorBytes == null) return
        stage = Math.max(stage, size / 4 + projectorBytes / 2 ** 30)
      } else stage = Math.max(stage, size)
    }
  }
  // Planning scenario: offload between stages and keep a quarter of the largest
  // denoiser or text encoder on the GPU. Keep codecs and attached adapters whole.
  const roundUp = (size: number) => Math.ceil(size * 10) / 10
  return {
    minimum: roundUp(headroom + Math.max(stage, main / 4 + adapters)),
    conservative: roundUp(headroom + main + other),
  }
}
