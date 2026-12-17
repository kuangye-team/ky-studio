import type { Asset } from '../../assets/types'
import type { Workflow } from '../types'

const examples: Record<string, string> = {
  text_to_video: 'At sunrise a seal slips off a rock and dives. The camera follows below the water as a trail of bubbles catches the light.',
  first_frame: 'Start with <Picture 1>. A breeze ripples the curtains and lifts a page of the open book. The camera slowly moves closer.',
  last_frame: 'Start close to the rippling water. Pull back past the reeds until the view settles exactly on <Picture 1>.',
  first_last_frame: 'From <Picture 1>, the paper lantern rises and turns gently as the sky darkens. Follow it in one smooth shot and settle on <Picture 2>.',
  storyboard: 'Open on the station in <Picture 1>. As the train arrives, cut to the waiting traveler in <Picture 2>. Brakes hiss and footsteps approach.',
  keyframes: 'The seedling in <Picture 1> unfolds toward the sunlight and grows into the flowering plant in <Picture 2>. Keep the pot still.',
  reference_media: 'The ceramic fox from <Picture 1> springs to life and tiptoes across a desk. Keep its blue glaze and chipped ear.',
  motion_transfer: 'The dancer from <Picture 1> follows the steps and turns in <Video 1>. Keep the whole body in view on a sunlit stage.',
  voice_reference: 'The guide from <Picture 1> smiles and says “Welcome to the garden” in the voice of <Audio 1>. Leaves rustle nearby.',
  speech_driven: 'The speaker in <Picture 1> looks into the lens and speaks in sync with <Audio 1>, nodding gently at the pauses.',
  edit_video: 'Turn the street in <Video 1> into a rainy evening. Warm windows reflect on the wet stones. Keep the pedestrians and camera movement.',
  change_outfit: 'Dress the cyclist in <Video 1> in a coral windbreaker with a white zip. Let the fabric flutter as the cyclist turns.',
  replace_subject: 'Replace the dancer in <Video 1> with the character in <Picture 1>. Match the hand movements, footwork and floor shadows.',
  erase: 'Remove the traffic cone in <Video 1>. Continue the gray paving stones behind it and keep their joints aligned as the camera passes.',
  extend_video: 'The boat continues around the bend. The camera glides behind it as the first harbor lights appear and gulls call overhead.',
  restore: 'a family picnic by a lake in the 1960s, soft daylight, striped blankets and natural skin tones',
}

export function videoExample(workflow: Pick<Workflow, 'operation' | 'series_id' | 'input_slots' | 'repair_type' | 'min_inputs'>, kinds: Asset['kind'][], t: (key: string) => string) {
  const { operation, series_id, input_slots } = workflow
  if (operation === 'text_to_video' && ['minimax-h3', 'pika-h3-flex', 'ltx-2.5', 'ltx-2.3'].includes(series_id)) {
    return t('A potter lifts a blue bowl from the wheel. The camera arcs slowly around her hands. Water drips into the tray and a radio hums in the next room.')
  }
  if (workflow.repair_type === 'Out of focus') {
    return t('Bring the out-of-focus cyclist and the brick storefront back into focus. Keep the original colors.')
  }
  if (series_id.startsWith('ltx-') && operation === 'change_outfit') {
    return t('A navy denim jacket with brass buttons, natural creases at the elbows and soft highlights on the shoulders.')
  }
  if (operation === 'change_outfit' && (kinds.includes('image') || workflow.min_inputs > 1)) {
    return t('Dress the cyclist in <Video 1> in the jacket from <Picture 1>. Match the seams, folds and highlights through each turn.')
  }
  if (operation === 'reference_media') {
    const parts = []
    if (kinds.includes('image')) parts.push(kinds.filter(k => k === 'image').length > 1
      ? 'The traveler from <Picture 1> crosses the square in <Picture 2>.'
      : 'Follow the traveler from <Picture 1> through a busy square.')
    if (kinds.includes('video')) parts.push('Match the slow tracking movement of <Video 1> through the crowd.')
    if (kinds.includes('audio')) parts.push('A guide says “This way” in the voice of <Audio 1> over the sound of footsteps.')
    if (parts.length) return parts.map(part => t(part)).join(' ')
    if (!input_slots.some(s => s.kind === 'image')) return ''
  }
  return examples[operation] ? t(examples[operation]) : ''
}

type Values = Record<string, string | number>

export function editDimensions(width: number, height: number, limits: NonNullable<Workflow['edit_video']>, values: Values) {
  if (values.edit_size === 'custom') {
    return { width: Number(values.edit_width), height: Number(values.edit_height) }
  }
  const ratio = Math.min(values.edit_size === 'maximum' ? Infinity : 1,
    limits.side / width, limits.side / height,
    (limits.short_side ?? limits.side) / Math.min(width, height))
  const even = (n: number) => Math.max(2, 2 * Math.floor((n * ratio + 1e-6) / 2))
  return { width: even(width), height: even(height) }
}

type Dimensions = { width: number; height: number }

export function linkedSize(source: Dimensions, max: Dimensions, axis: keyof Dimensions, value: number) {
  const other = axis === 'width' ? 'height' : 'width'
  const selected = Math.min(max[axis], Math.max(2, Math.round(value / 2) * 2))
  const scaled = Math.round(selected * source[other] / source[axis] / 2) * 2
  const paired = Math.max(2, Math.min(max[other], scaled))
  return axis === 'width'
    ? { edit_width: selected, edit_height: paired }
    : { edit_height: selected, edit_width: paired }
}

export function validEditSize(source: Dimensions, max: Dimensions, size: Dimensions) {
  const { width, height } = size
  return width >= 2 && height >= 2 && width <= max.width && height <= max.height &&
    width % 2 === 0 && height % 2 === 0 &&
    Math.abs(width * source.height - height * source.width) < 2 * Math.max(source.width, source.height)
}
