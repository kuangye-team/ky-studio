import { themePacks } from 'virtual:theme-packs'
import type { Theme } from './themes'

// The active theme and its previews share one download and one set of URLs per document.
const requested = new Set<Theme['id']>()

export async function loadThemeArtwork(id: Theme['id']) {
  if (requested.has(id)) return
  requested.add(id)
  try {
    const { url, size, files } = themePacks[id]
    const response = await fetch(url)
    if (!response.ok) throw new Error(`Theme ${id}: HTTP ${response.status}`)
    const pack = await response.blob()
    if (pack.size !== size) throw new Error(`Incomplete theme: ${id}`)
    const style = document.documentElement.style
    for (const [name, [start, end, type]] of Object.entries(files)) {
      const image = URL.createObjectURL(pack.slice(start, end, type))
      style.setProperty(`--art-${id}-${name}`, `url("${image}")`)
    }
  } catch {
    // Keep the theme colors and allow the next selection or reconnect to retry.
    requested.delete(id)
    if (!navigator.onLine) window.addEventListener('online', () => loadThemeArtwork(id), { once: true })
  }
}
