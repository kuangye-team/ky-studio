import type { Asset, Kind } from '../assets/types'
import type { AssetInput } from '../jobs/types'
import type { InputSlot, Mode, Workflow } from './types'
import type { Translate } from '../../shared/i18n'
import { kindForRole } from './references/mentions'
import { bindReferences } from './video/references'

export type MediaSelection = {
  original?: string
  references: string[]
  slotIds: Record<string, string | undefined>
  materialIds: string[]
  materialKinds: Record<string, Kind>
}

export function initialMedia(mode: Mode, inputs: AssetInput[] = [], materialIds?: string[]): MediaSelection {
  return {
    original: mode === 'i2i' ? inputs.find(i => i.role === 'source_image')?.asset_id : undefined,
    references: inputs.filter(i => i.role === 'reference_image').map(i => i.asset_id),
    slotIds: Object.fromEntries(inputs.map(i => [i.role, i.asset_id])),
    materialKinds: Object.fromEntries(inputs.map(input => [input.asset_id, kindForRole(input.role)])),
    materialIds: mode === 'r2v' ? materialIds ?? inputs.map(i => i.asset_id) : [],
  }
}

export function referenceCapacity(workflow?: Workflow) {
  return workflow?.kind === 'image' ? Math.max(0, workflow.max_inputs - Number(workflow.mode === 'i2i')) : 0
}

export function fitImages(media: MediaSelection, workflow: Workflow): MediaSelection {
  return {
    ...media,
    original: workflow.max_inputs ? media.original : undefined,
    references: media.references.slice(0, referenceCapacity(workflow)),
  }
}

export function bindInputs(
  workflow: Workflow, media: MediaSelection, materials: Asset[], t: Translate, locale: string,
): { inputs: AssetInput[]; referenceIssue?: string } {
  if (workflow.mode === 'r2v') {
    const { inputs, issue } = bindReferences(workflow, materials, t, locale)
    return { inputs, referenceIssue: materials.length !== media.materialIds.length
      ? t('Some reference files are missing. Remove them and select them again.') : issue }
  }
  if (workflow.kind === 'image') {
    return { inputs: [
      ...(media.original ? [{ role: 'source_image', asset_id: media.original }] : []),
      ...media.references.map(asset_id => ({ role: 'reference_image', asset_id })),
    ] }
  }
  return { inputs: workflow.input_slots.flatMap(({ role }) => {
    const asset_id = media.slotIds[role]
    return asset_id ? [{ role, asset_id }] : []
  }) }
}

export function visibleSlots(workflow?: Workflow): InputSlot[] {
  if (!workflow || workflow.kind === 'image' || workflow.mode === 'r2v') return []
  return workflow.input_slots
}
