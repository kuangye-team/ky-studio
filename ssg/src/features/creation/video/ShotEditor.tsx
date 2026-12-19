import { ArrowDown, ArrowUp, Plus, Trash2 } from 'lucide-react'
import { useTranslation } from '../../../shared/i18n'
import { lazy, Suspense } from 'react'
import type { References } from '../references/mentions'
import type { PromptLibrary } from '../prompt/PromptDocuments'
import ExamplePicker, { type ExampleSelection } from '../prompt/ExamplePicker'
import { newShot, type Shot, type ShotDraft } from './shotPrompt'

const PromptEditor = lazy(() => import('../prompt/PromptEditor'))

type Props = {
  ideas: ExampleSelection
  draft: ShotDraft
  change: (draft: ShotDraft) => void
  references?: References
  library: PromptLibrary
  disabled: boolean
}
const transitions = { cut: 'Cut', match: 'Match cut', dissolve: 'Dissolve' } as const

export default function ShotEditor({ ideas, draft, change, references, library, disabled }: Props) {
  const { t } = useTranslation()
  const { shots } = draft
  function update(index: number, values: Partial<Shot>) {
    change({ ...draft, shots: shots.map((s, i) => i === index ? { ...s, ...values } : s) })
  }
  function move(from: number, to: number) {
    const next = [...shots]
    next[from] = shots[to]
    next[to] = shots[from]
    change({ ...draft, shots: next })
  }
  function field(id: string, label: string, placeholder: string, value: string, onChange: (value: string) => void) {
    if (references) return <Suspense fallback={null}>
      <PromptEditor compact canMention references={references} library={library} disabled={disabled}
        label={label} value={value} onChange={onChange} placeholder={placeholder} />
    </Suspense>
    return <textarea id={id} rows={id === 'sound' ? 2 : 3} required={id !== 'sound'} maxLength={library.maxLength}
      aria-label={label} value={value} placeholder={placeholder} onChange={event => onChange(event.target.value)} />
  }
  const sound = t('Sound across shots (optional)')
  return <div className="shot-editor">
    <p className="field-help">{t('All shots share the video duration. For short clips, try one small change per shot.')}</p>
    <ExamplePicker {...ideas} disabled={disabled} />
    {shots.map((shot, index) => {
      const title = t('Shot {{number}}', { number: index + 1 })
      return <section className="shot-card" key={index} aria-label={title}>
        <div className="shot-heading">
          <label htmlFor={references ? undefined : 'scene-' + index}>{title}</label>
          <button type="button" aria-label={t('Move shot up')} disabled={!index} onClick={() => move(index, index - 1)}><ArrowUp size={16}/></button>
          <button type="button" aria-label={t('Move shot down')} disabled={index === shots.length - 1} onClick={() => move(index, index + 1)}><ArrowDown size={16}/></button>
          {shots.length > 2 && <button type="button" aria-label={t('Remove shot')}
            onClick={() => change({ ...draft, shots: shots.filter((_, i) => i !== index) })}><Trash2 size={15}/></button>}
        </div>
        {index > 0 && <div className="shot-transitions" role="group" aria-label={t('Transition')}>
          {(Object.keys(transitions) as Shot['transition'][]).map(key => <button key={key} type="button"
            aria-pressed={shot.transition === key} onClick={() => update(index, { transition: key })}>{t(transitions[key])}</button>)}
        </div>}
        {field('scene-' + index, title, index ? t('Describe the next shot')
          : t('What happens first?'), shot.text, text => update(index, { text }))}
      </section>
    })}
    {shots.length < 4 && <button type="button" className="small-button"
      onClick={() => change({ ...draft, shots: [...shots, newShot()] })}><Plus size={15}/>{t('Add shot')}</button>}
    {!references && <label htmlFor="sound">{sound}</label>}
    {field('sound', sound, t('What can you hear?'), draft.sound,
      value => change({ ...draft, sound: value }))}
  </div>
}
