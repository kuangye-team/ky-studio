import { useEffect, useState } from 'react'

export function usePreferenceKey(...parts: string[]) {
  return JSON.stringify(['studio', 'workspace', ...parts])
}

export function readPreference<T>(key: string, fallback: T): T {
  try {
    const value = localStorage.getItem(key)
    return value === null ? fallback : JSON.parse(value) ?? fallback
  } catch {
    return fallback
  }
}

export function writePreference(key: string, value: unknown) {
  try {
    localStorage.setItem(key, JSON.stringify(value))
  } catch {
    // The current form remains usable when browser storage is unavailable.
  }
}

export function usePreference<T>(key: string, fallback: T, initial?: T) {
  const [value, setValue] = useState<T>(() => initial ?? readPreference(key, fallback))
  useEffect(() => writePreference(key, value), [key, value])
  return [value, setValue] as const
}
