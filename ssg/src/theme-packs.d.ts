declare module 'virtual:theme-packs' {
  export const themePacks: Record<import('./shared/themes').Theme['id'], {
    url: string
    size: number
    files: Record<string, [start: number, end: number, type: string]>
  }>
}
