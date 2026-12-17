const cuts = {
  cut: 'The shot cuts to the next view.',
  match: 'A match cut connects the two shots.',
  dissolve: 'The image dissolves into the next shot.',
}

export type Shot = { text: string; transition: keyof typeof cuts }
export type ShotDraft = { enabled: boolean; shots: Shot[]; sound: string }
export function newShot(text = ''): Shot {
  return { text, transition: 'cut' }
}

export function shotPrompt(draft: ShotDraft, translate: (s: string) => string) {
  const parts = draft.shots.flatMap(({ text, transition }, i) => {
    const scene = text.trim()
    const sentence = scene && !/[\p{Sentence_Terminal}"']$/u.test(scene) ? scene + '.' : scene
    return i ? [translate(cuts[transition]), sentence] : [sentence]
  })
  return [...parts, draft.sound.trim()].filter(Boolean).join(' ')
}
