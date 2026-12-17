import { useEffect, useState } from 'react'
import { readPreference, usePreferenceKey, writePreference } from '../../shared/preferences'
import { hfMirror, normalizeMirror, type Mirror } from './files'

const changed = 'studio-mirrors-changed'

function load(key: string) {
  const entries = readPreference<Mirror[]>(key, [hfMirror])
  return Array.isArray(entries) ? entries.filter(item =>
    typeof item?.name === 'string' && typeof item.base === 'string' && normalizeMirror(item.base) === item.base
  ) : []
}

export function useMirrors() {
  const key = usePreferenceKey('huggingface-mirrors')
  const [mirrors, setMirrors] = useState(() => load(key))
  useEffect(() => {
    const refresh = (event: Event) => {
      if (event instanceof StorageEvent && event.key && event.key !== key) return
      setMirrors(load(key))
    }
    window.addEventListener(changed, refresh)
    window.addEventListener('storage', refresh)
    return () => {
      window.removeEventListener(changed, refresh)
      window.removeEventListener('storage', refresh)
    }
  }, [key])
  function save(next: Mirror[]) {
    writePreference(key, next)
    window.dispatchEvent(new Event(changed))
    setMirrors(next)
  }
  return [mirrors, save] as const
}
