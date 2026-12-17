import type { Plugin } from 'vite'

export function themePacks(themes: readonly { id: string }[]): Plugin
