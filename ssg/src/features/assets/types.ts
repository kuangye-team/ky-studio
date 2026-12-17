import type { LicenseInfo } from '../licenses/terms'

export type Kind = 'image' | 'audio' | 'video'
export interface Asset {
  id: string
  license?: LicenseInfo | null
  name: string
  kind: Kind | 'document'
  origin: 'input' | 'generated'
  url: string
  mime: string
  size: number
  created_at: string
}

export type PreviewFile = Pick<Asset, 'name' | 'kind' | 'url' | 'mime'> & { id?: string }
export const kinds: Record<Asset['kind'], string> = { image: 'Image', audio: 'Audio', video: 'Video', document: 'Document' }
