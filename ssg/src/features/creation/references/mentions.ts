import rules from '../../../../../shared/business/locales/references.json'
import type { Asset, Kind } from '../../assets/types'
import type { AssetInput } from '../../jobs/types'
import type { MediaSelection } from '../inputBinding'
import type { Workflow } from '../types'

export interface MediaReference {
  label: string
  kind: Kind
  id?: string
  asset?: Asset
}

export interface References {
  items: MediaReference[]
  loading: boolean
}

function formatMention(kind: Kind, index: number | string) {
  return '@' + kind + index
}

// Uncaptured matches skip code, URLs and email prefixes, as in the workflow binder.
const pattern = new RegExp(rules.mentionPattern, 'gi')

export function* parseMentions(text: string) {
  for (const match of text.matchAll(pattern)) {
    if (!match[1]) continue
    const kind = match[1].toLowerCase() as Kind
    const label = formatMention(kind, match[2].replace(/^0+(?=\d)/, ''))
    yield { from: match.index, to: match.index + match[0].length, label, kind }
  }
}

export function missingMention(text: string, references: References) {
  for (const { label } of parseMentions(text)) {
    if (!references.items.some(item => item.label === label && item.asset)) return label
  }
}

type Position = { kind: Kind; id?: string }

function numberPositions(positions: Position[], assets: Map<string, Asset>, loading: boolean): References {
  const counts = { image: 0, audio: 0, video: 0 }
  const items = positions.map(({ kind, id }) => ({
    kind, id, label: formatMention(kind, ++counts[kind]), asset: id ? assets.get(id) : undefined,
  }))
  return { items, loading }
}

// A deleted file no longer has metadata. Its original role still reserves a number.
export function kindForRole(role: string): Kind {
  if (role.includes('audio') || role === 'voice_reference') return 'audio'
  if (role.includes('video') || role === 'motion_reference') return 'video'
  return 'image'
}

export function jobReferences(inputs: AssetInput[], assets: Asset[], loading: boolean) {
  const byId = new Map(assets.map(asset => [asset.id, asset]))
  const positions = inputs.map(({ role, asset_id: id }): Position => {
    const kind = byId.get(id)?.kind
    return { id, kind: kind && kind !== 'document' ? kind : kindForRole(role) }
  })
  return numberPositions(positions, byId, loading)
}

export function buildMediaReferences(workflow: Workflow, media: MediaSelection, byId: Map<string, Asset>, loading: boolean) {
  const positions: Position[] = []
  if (workflow.mode === 'r2v') {
    for (const id of media.materialIds) {
      const kind = byId.get(id)?.kind ?? media.materialKinds[id]
      // Without the kind, subsequent numbers can't be resolved safely.
      if (!kind || kind === 'document') return { items: [], loading }
      positions.push({ kind, id })
    }
  } else if (workflow.kind === 'image') {
    if (workflow.mode === 'i2i') positions.push({ kind: 'image', id: media.original })
    for (const id of media.references) positions.push({ kind: 'image', id })
  } else {
    for (const { role, kind } of workflow.input_slots) positions.push({ kind, id: media.slotIds[role] })
  }
  return numberPositions(positions, byId, loading)
}

// A removed input moves to the first vacant number. Remaining mentions follow
// their files, and the next file of this kind fills the vacancy.
export function renumberMentions(before: References, nextIds: string[]) {
  const labels = new Map<string, string>()
  const order = new Map(nextIds.map((id, i) => [id, i]))
  for (const kind of ['image', 'audio', 'video'] as const) {
    const entries = before.items.filter((item): item is MediaReference & { id: string } => item.kind === kind && !!item.id)
    const sorted = [...entries].sort((a, b) => (order.get(a.id) ?? Infinity) - (order.get(b.id) ?? Infinity))
    sorted.forEach((item, i) => labels.set(item.label, entries[i].label))
  }
  return (text: string) => {
    let result = '', last = 0
    for (const { from, to, label } of parseMentions(text)) {
      const replacement = labels.get(label)
      if (!replacement || replacement === label) continue
      result += text.slice(last, from) + replacement
      last = to
    }
    return result + text.slice(last)
  }
}
