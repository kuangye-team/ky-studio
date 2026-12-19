export const themes = [
  { id: 'ink', name: 'A Lone Skiff', description: 'Ink wash · Light' },
  { id: 'hill', name: 'Windy Hill', description: 'Storybook · Light' },
  { id: 'journal', name: 'Sunny Sails', description: 'Pencil journal · Light' },
  { id: 'tabby', name: 'Tabby Studio', description: 'Paper collage · Light' },
  { id: 'space', name: 'Deep Space Voyage', description: 'Sci-fi · Dark' },
] as const

export type Theme = typeof themes[number]
