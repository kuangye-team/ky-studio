import { invoke } from '@tauri-apps/api/core'
import { getCurrentWindow } from '@tauri-apps/api/window'

declare global {
  interface Window { __SKIFF_DESKTOP__?: string }
}

let pending = Promise.resolve()

// Tauri excludes interactive descendants of a deep drag region.
export const windowDragRegion = window.__SKIFF_DESKTOP__ === 'macos' ? 'deep' : undefined

export function initializeDesktop() {
  const platform = window.__SKIFF_DESKTOP__
  if (!platform) return
  const root = document.documentElement
  root.dataset.desktop = platform
  if (platform !== 'macos') return

  const current = getCurrentWindow()
  function syncFullscreen() {
    void current.isFullscreen()
      .then(fullscreen => root.toggleAttribute('data-fullscreen', fullscreen))
      .catch(error => console.error('Could not read the window state', error))
  }
  void current.onResized(syncFullscreen).then(syncFullscreen)
    .catch(error => console.error('Could not listen for window size changes', error))
}

// Apply changes in order, even when switching back before the first call finishes.
export function syncWindowTheme(scheme: string, color: string) {
  if (!window.__SKIFF_DESKTOP__) return
  pending = pending
    .then(() => invoke<void>('set_window_theme', { scheme, color }))
    .catch(error => console.error('Could not update the window theme', error))
  return pending
}
