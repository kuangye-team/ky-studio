import { accepts } from './parameterSchema'
import type { Asset } from '../assets/types'
import type { JobPayload } from '../jobs/types'
import type { Workflow } from './types'
import type { Translate } from '../../shared/i18n'
import { referencePromptError } from './video/references'
import type { ShotDraft } from './video/shotPrompt'
import { editDimensions, validEditSize } from './video/scenes'
import { audioParameterLabel, isAudioSetting } from './audio/parameters'

export const promptLimit = 16000

interface Context {
  media: Asset[]
  referenceIssue?: string
  shots?: ShotDraft
  videoSource?: { width: number; height: number; seconds: number }
  audioHint: string
}

export function validateCreation(
  workflow: Workflow, request: JobPayload, context: Context, t: Translate, format: Translate,
): { message: string; group?: 'output' | 'advanced' } | undefined {
  const { inputs, prompt, params: values } = request
  const { media, referenceIssue, shots, videoSource } = context
  const image = workflow.kind === 'image'
  const audio = workflow.kind === 'audio'
  const freeReferences = workflow.mode === 'r2v'
  if (workflow.edit_video && values.edit_size === 'custom') {
    const size = { width: Number(values.edit_width), height: Number(values.edit_height) }
    if (!videoSource || !validEditSize(videoSource,
      editDimensions(videoSource.width, videoSource.height, workflow.edit_video, { edit_size: 'maximum' }), size)) {
      return { message: 'Keep the original video proportions and stay within the size limit.', group: 'output' }
    }
  }
  if (workflow.parameters.includes('target') && !String(values.target).trim()) {
    return { message: 'Name the clothing to change.' }
  }
  const available = Math.min(videoSource?.seconds ?? Infinity, workflow.edit_video?.seconds ?? Infinity)
  if (workflow.parameters.includes('frame_time') &&
    Math.round(Number(values.frame_time) * 24) >= Math.round(Math.min(Number(values.duration), available) * 24)) {
    return { message: 'Choose a frame within the part of the video you are editing.' }
  }
  if (shots?.shots.some(shot => !shot.text.trim())) return { message: 'Describe each shot before continuing.' }
  if (workflow.prompt_required !== false && !prompt) {
    return { message: audio ? context.audioHint : 'Enter the prompt first.' }
  }
  if (workflow.min_prompt_length && Array.from(prompt).length < workflow.min_prompt_length) {
    return { message: format('Enter at least {{workflowMin_prompt_length}} characters of dialogue.', { workflowMin_prompt_length: workflow.min_prompt_length }) }
  }
  if (prompt.length > promptLimit) return { message: format('Use up to {{limit}} characters.', { limit: promptLimit }) }
  if (workflow.mode === 'i2i' && !inputs.some(i => i.role === 'source_image')) {
    return { message: 'Add the original image to edit first.' }
  }
  if (!audio) {
    const issue = referenceIssue || referencePromptError(prompt, media, t, !freeReferences)
      || referencePromptError(String(values.negative_prompt ?? ''), media, t, !freeReferences)
    if (issue) return { message: issue }
  }
  if (!image && !freeReferences) {
    const required = workflow.input_slots.slice(0, Math.max(workflow.min_inputs, inputs.length))
    const missing = required.find(slot => !inputs.some(i => i.role === slot.role))
    if (missing) return { message: format('Add this required file: {{label}}.', { label: missing.label }) }
  }
  if (inputs.length < workflow.min_inputs) {
    return { message: format(image ? 'Add at least {{count}} reference images.' : 'Add at least {{count}} media files.', { count: workflow.min_inputs }) }
  }
  if (audio) {
    const missing = workflow.parameters.find(key => {
      const rule = workflow.parameter_schema[key]
      return rule.type === 'string' && rule.required && !String(values[key] ?? '').trim()
    })
    if (missing) return {
      message: format('Fill in {{label}}.', { label: audioParameterLabel(missing) }),
      group: isAudioSetting(missing) ? 'output' : undefined,
    }
  }
  for (const [key, value] of Object.entries(values)) {
    const rule = workflow.parameter_schema[key]
    if (accepts(rule, value)) continue
    const output = isAudioSetting(key) || ['width', 'height', 'duration', 'frames'].includes(key)
    return {
      message: rule?.type === 'string' ? 'Check the creation settings and media files.' : 'Check the numbers in the generation settings.',
      group: output ? 'output' : 'advanced',
    }
  }
}
