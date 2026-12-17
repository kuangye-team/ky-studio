import instanceScenes from '../../../../shared/business/scenes.json'
import type { Scene, Engine } from './types'

const { scenes } = instanceScenes

export function hasPublicLibrary(scene: Scene) {
  return scenes.some(s => s.id === scene && s.providers.includes('autodl'))
}

export function remoteSceneLabel(scene: Scene) {
  return scene === 'standard' ? 'Standard container' : scenes.find(s => s.id === scene)?.label || ''
}

export const engineLabels: Record<Engine['status'], string> = {
  running: 'Running',
  starting: 'Starting',
  stopped: 'Stopped',
  error: 'Connection error',
}
