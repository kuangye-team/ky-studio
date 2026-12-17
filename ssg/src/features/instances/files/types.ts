import type { PreviewFile } from '../../assets/types'

export type Feature = 'upload' | 'rename' | 'delete'

export interface FileListing {
  revision: string
  destinations: string[]
  items: (InstanceFile | { path: string; directory: true; read_only: boolean })[]
  total: number
  next_offset: number | null
  limited: boolean
  features: Feature[]
}

export interface InstanceFile {
  directory?: false
  path: string
  path_index?: number
  kind?: PreviewFile['kind'] | 'file'
  mime?: string
  mtime?: number | null
  size: number | null
  read_only?: boolean
  link_state?: 'linked' | 'broken'
}

export type FileAction =
  | { kind: 'upload'; folder: string; files?: File[] }
  | { kind: 'rename' | 'delete'; file: InstanceFile }
