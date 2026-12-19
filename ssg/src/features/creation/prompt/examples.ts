import imageCatalog from '../../../../../shared/business/image_scenes.json'
import images from '../../../../../shared/business/locales/examples/image.json'
import references from '../../../../../shared/business/locales/examples/reference.json'
import scenes from '../../../../../shared/business/locales/examples/image-scenes.json'
import motion from '../../../../../shared/business/locales/examples/motion.json'
import video from '../../../../../shared/business/locales/examples/video.json'
import videoCues from '../../../../../shared/business/locales/video.json'
import media from '../../../../../shared/business/locales/examples/media.json'
import themes from '../../../../../shared/business/locales/examples/themes.json'
import shots from '../../../../../shared/business/locales/examples/shots.json'
import type { Asset } from '../../assets/types'
import type { Workflow } from '../types'
import { newShot, type ShotDraft } from '../video/shotPrompt'

type Copy = { en: string; 'zh-CN': string }
type Examples = Record<string, Copy & { target?: Copy }>
type Series = Record<string, Examples | string>
type Recipe = Pick<Workflow, 'mode' | 'kind' | 'operation' | 'series_id' | 'input_slots' | 'repair_type' | 'min_inputs' | 'parameters'>
export type PromptExample = {
  theme: string
  story: string
  title: string
  level: string
  text: string
  tip?: string
  target?: string
  shots?: ShotDraft
}

const ideas = Object.entries(themes.stories).flatMap(([story, { levels, ...details }]) =>
  Object.entries(levels).map(([level, theme]) => ({ theme, story, level, ...details })))
const profiles: Record<string, { step: number; r2i?: string }> = imageCatalog.profiles
const imageScenes: Record<string, Examples> = scenes
const videoScenes: Record<string, Examples> = video
const motionSeries: Record<string, Series> = motion
const sequences: Record<string, { opening: Copy; frame: Copy; next: Copy; sound: Copy }> = shots

function bySeries(series: Series, id: string) {
  const entry = series[id]
  const group = typeof entry === 'string' ? series[entry] : entry
  return typeof group === 'object' ? group : undefined
}

function imageGroup(series: string, scene: string, count: number) {
  if (scene === 'text') return bySeries(images, series)
  if (count > 1 && imageScenes[scene + '_pair']) return imageScenes[scene + '_pair']
  if (scene === 'reference') return bySeries(references, series)
  if (scene === 'sketch' && profiles[series]?.r2i === 'edges') return imageScenes.edges
  return imageScenes[scene]
}

function videoGroup(workflow: Recipe, kinds: Asset['kind'][]) {
  const { operation, input_slots, series_id } = workflow
  if (operation === 'reference_media') {
    if (kinds.some(kind => !input_slots.some(slot => slot.kind === kind))) return
    if (kinds.filter(kind => kind === 'image').length > 1) return videoScenes.reference_pair
    if (kinds.length && !kinds.includes('image')) {
      return kinds.includes('video') ? videoScenes.reference_video : videoScenes.reference_audio
    }
    if (!input_slots.some(slot => slot.kind === 'image')) return
  }
  if (motionSeries[operation]) return bySeries(motionSeries[operation], series_id)
  if (workflow.repair_type === 'Out of focus') return videoScenes.deblur
  if (input_slots.some(slot => slot.role === 'edited_frame')) return videoScenes[operation + '_frame']
  if (operation === 'change_outfit' && workflow.parameters.includes('target')) return videoScenes.change_outfit_mask
  if ((kinds.includes('image') || workflow.min_inputs > 1) && videoScenes[operation + '_pair']) {
    return videoScenes[operation + '_pair']
  }
  return videoScenes[operation]
}

function nextStep(operation: string, scene: string, count: number, idea: typeof ideas[number]) {
  if (operation === 'text_to_image') {
    if (idea.level === 'Cinematic') return idea.mix
    if (idea.level === 'More detail') return idea.edit
    return idea.animate
  }
  if (operation === 'edit_image' && scene === 'edit') return themes.tips.animatePair
  if (scene === 'reference' && count < 2 && idea.level === 'More detail') return themes.tips.movement
  if (operation === 'text_to_video' || operation === 'first_frame') return idea.editVideo
}

export function promptExamples(workflow: Recipe, scene: string, kinds: Asset['kind'][], locale: string, multishot = false): PromptExample[] {
  const lang = locale === 'zh-CN' ? locale : 'en'
  const join = (...sentences: string[]) => sentences.join(lang === 'en' ? ' ' : '')
  const group = workflow.kind === 'image' ? imageGroup(workflow.series_id, scene, kinds.length) : videoGroup(workflow, kinds)
  if (!group) return []
  const edit = workflow.mode === 'i2i' || (workflow.mode === 'v2v' && workflow.operation !== 'extend_video')
  return ideas.map(item => {
    const { theme, story, title } = item
    const level = edit && item.level === 'Cinematic' ? 'Precise edit' : item.level
    const tip = nextStep(workflow.operation, scene, kinds.length, item)?.[lang]
    const idea = { theme, story, title: title[lang], level, tip }
    // Visual edits keep the source soundtrack. Only new footage needs a sound direction.
    const noDialogue = workflow.kind === 'video' && !edit && 'noDialogue' in item && item.noDialogue
    const withSoundRule = (text: string) => noDialogue ? join(text, videoCues.noDialogue[lang]) : text
    if (multishot) {
      const sequence = sequences[theme]
      const first = workflow.operation === 'first_frame' ? sequence.frame[lang] : sequence.opening[lang]
      const second = sequence.next[lang]
      const sound = withSoundRule(sequence.sound[lang])
      return {
        ...idea, text: join(first, second, sound),
        shots: { enabled: true, shots: [newShot(first), newShot(second)], sound },
      }
    }
    const entry = group[theme]
    let text = entry[lang]
    if (workflow.operation === 'reference_media') {
      if (kinds.includes('video') && kinds.includes('image')) text = join(text, media.video[lang])
      if (kinds.includes('audio') && (kinds.includes('image') || kinds.includes('video'))) {
        text = join(text, noDialogue ? media.ambience[lang] : media.audio[lang])
      }
    }
    return { ...idea, text: withSoundRule(text), target: entry.target?.[lang] }
  })
}

// A detailed version may start with the entire shorter prompt. Match the longest
// opening first, even after switching languages or adding a personal direction.
const catalogs: Series[] = [images, references, imageScenes, videoScenes, ...Object.values(motionSeries)]
const openings = catalogs.flatMap(catalog => Object.values(catalog).flatMap(group =>
  typeof group === 'string' ? [] : Object.entries(group).map(([theme, copy]) => ({ theme, copy }))))
for (const [theme, { opening, frame }] of Object.entries(shots)) {
  openings.push({ theme, copy: opening }, { theme, copy: frame })
}
const prefixes = openings.flatMap(({ theme, copy }) => [copy.en, copy['zh-CN']].map(text => ({ theme, text })))
  .sort((a, b) => b.text.length - a.text.length)

export function themeForPrompt(prompt: string) {
  if (!prompt) return
  return prefixes.find(({ text }) => prompt.startsWith(text))?.theme
}
