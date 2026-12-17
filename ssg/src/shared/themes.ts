export const themes = [
  { id: 'ink', name: 'A Lone Skiff', description: 'Ink wash · Light' },
  { id: 'hill', name: 'Windy Hill', description: 'Storybook · Light' },
  { id: 'harbor', name: 'Starlight Harbor', description: 'Storybook · Dark' },
  { id: 'space', name: 'Deep Space Voyage', description: 'Sci-fi · Dark' },
] as const

export type Theme = typeof themes[number]
