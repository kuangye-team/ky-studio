import references from '../../../../../shared/business/locales/references.json'
import { kinds, type Asset, type Kind } from '../../assets/types'
import type { AssetInput } from '../../jobs/types'
import type { Workflow } from '../types'
import type { Translate } from '../../../shared/i18n'

function byKind(assets: Asset[], kind: Kind) {
  return assets.filter((asset) => asset.kind === kind)
}

const mediaNames = { image: 'Images', video: 'Videos', audio: 'Audio clips' }
const mention = new RegExp(references.mentionPattern, 'gi')
const mentionKinds: Record<string, Kind> = references.labels as Record<string, Kind>

export function referenceRequirements(workflow: Workflow, t: Translate, locale: string) {
  const limits = workflow.reference_limits
  const list = new Intl.ListFormat(locale)
  if (!limits) {
    return t('Add one file for each reference: {{items}}.', {
      items: list.format(workflow.input_slots.map(slot => t(slot.label))),
    })
  }
  if (workflow.input_slots.length === 1 && !workflow.reference_duration) {
    const { kind } = workflow.input_slots[0]
    return t('Add {{min}} to {{max}} reference files of this type: {{kind}}.', {
      min: workflow.min_inputs, max: limits[kind], kind: t(kinds[kind]),
    })
  }
  const perKind = list.format(workflow.input_slots.map(({ kind }) =>
    t('{{media}}: up to {{limit}}', { media: t(mediaNames[kind]), limit: limits[kind] }),
  ))
  const total = workflow.input_slots.length > 1
    ? t('{{items}}. Up to {{total}} files in total.', { items: perKind, total: workflow.max_inputs })
    : perKind + '.'
  const duration = workflow.reference_duration
  return duration ? total + ' ' + t('Each audio or video clip must be {{min}}–{{max}} seconds, with up to {{total}} seconds per type.', {
    min: duration.min, max: duration.max, total: duration.total,
  }) : total
}

export function bindReferences(workflow: Workflow, assets: Asset[], t: Translate, locale: string): { inputs: AssetInput[]; issue?: string } {
  const slots = [...workflow.input_slots]
  const inputs: AssetInput[] = []
  const counts = { image: 0, video: 0, audio: 0 }
  for (const asset of assets) {
    const slotIndex = slots.findIndex((slot) => slot.kind === asset.kind)
    const allowed = workflow.input_slots.filter(slot => slot.kind === asset.kind)
    const kind = allowed[0]?.kind
    const limit = workflow.reference_limits?.[kind] ?? allowed.length
    if (!limit) return { inputs, issue: t('{{model}} does not support this media type: {{kind}}.', {
      model: t(workflow.model_name), kind: t(kinds[asset.kind]),
    }) }
    if (++counts[kind] > limit) {
      return { inputs, issue: t('This model has a limit of {{limit}} for {{media}}. Remove extra files or switch models.', {
        limit, media: t(mediaNames[kind]),
      }) }
    }
    inputs.push({ role: slots[slotIndex].role, asset_id: asset.id })
    if (!workflow.reference_limits) slots.splice(slotIndex, 1)
  }
  if (assets.length > workflow.max_inputs) {
    return { inputs, issue: t('This model supports up to {{total}} reference files. Remove the extra files.', { total: workflow.max_inputs }) }
  }
  if (!workflow.reference_limits && slots.length) {
    return { inputs, issue: t('Add the missing references: {{items}}.', {
      items: new Intl.ListFormat(locale).format(slots.map(slot => t(slot.label))),
    }) }
  }
  if (assets.length < workflow.min_inputs) return { inputs, issue: t('Add at least one reference file.') }
  return { inputs }
}

export function referencePromptError(text: string, assets: Asset[], t: Translate, tagsOnly = false) {
  for (const [label, native, , nativeNumber, alias, , number] of text.matchAll(mention)) {
    if (tagsOnly && !native) continue
    const kind = mentionKinds[(native || alias).toLowerCase()]
    if (!byKind(assets, kind)[Number(nativeNumber || number) - 1]) {
      return t('No media file matches “{{label}}” in your prompt. Check the number.', { label })
    }
  }
  return ''
}
