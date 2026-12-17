import type { Workflow } from '../types'

const labels: Record<string, string> = {
  voice_description: 'Voice description',
  reference_text: 'Transcript of reference audio',
  speaker: 'Voice',
  lyrics: 'Lyrics',
  duration: 'Duration (seconds)',
  bpm: 'Tempo (BPM)',
  language: 'Language',
}

export function isAudioTextField(key: string) {
  return ['lyrics', 'voice_description', 'reference_text'].includes(key)
}

export function audioParameterLabel(key: string, workflow?: Workflow) {
  if (key === 'duration' && (workflow?.series_id === 'minimax-music-3' || workflow?.series_id === 'yue2')) {
    return 'Maximum duration (seconds)'
  }
  return labels[key] ?? key
}

export function isAudioSetting(key: string) {
  return key in labels && !isAudioTextField(key)
}

export const isAudioField = (key: string) => key in labels
