import { useQuery } from '@tanstack/react-query'
import { resource } from '../../shared/api/query'

export const sources = {
  auto: 'Automatic (recommended)',
  direct: 'Direct (npm)',
  mirror: 'Mirror (npmmirror)',
  huawei: 'Huawei Cloud',
  tencent: 'Tencent Cloud',
}
export type Source = keyof typeof sources
export const tools = ['ffmpeg', 'ffprobe'] as const
type Installation = Record<typeof tools[number], { version: string | null; path: string | null }>
export const ready = (copy: Installation) => tools.every(name => !!copy[name].version)
export interface FFmpeg {
  mode: 'system' | 'downloaded'
  directory: string
  source: Source
  system: Installation
  downloaded: Installation
  download: {
    status: 'idle' | 'testing' | 'downloading' | 'installing' | 'error'
    source: Exclude<Source, 'auto'> | null
    downloaded: number
    total: number
    error: string | null
  }
}
export const endpoint = '/components/ffmpeg'
export const transferring = (data?: FFmpeg) => !!data && ['testing', 'downloading', 'installing'].includes(data.download.status)

export const ffmpegQuery = resource<FFmpeg>(['components', 'ffmpeg'], endpoint)

export function ffmpegSetup(data: FFmpeg) {
  if (ready(data[data.mode])) return undefined
  return transferring(data) ? 'installing' : 'setup'
}

// Keep the sidebar up to date even after the download dialog is closed.
export function useFFmpegSetup() {
  return useQuery({
    ...ffmpegQuery,
    select: ffmpegSetup,
    staleTime: 15_000,
    refetchOnWindowFocus: true,
    refetchInterval: ({ state }) => transferring(state.data) ? (state.error ? 3000 : 900) : false,
  }).data
}
