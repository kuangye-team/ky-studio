import { ArrowDown, ArrowUp, Plus, Trash2 } from 'lucide-react'
import { useTranslation } from '../../../shared/i18n'
import { newShot, type Shot, type ShotDraft } from './shotPrompt'

type Props = { draft: ShotDraft; change: (draft: ShotDraft) => void }
const transitions = { cut: 'Cut', match: 'Match cut', dissolve: 'Dissolve' } as const

export default function ShotEditor({ draft, change }: Props) {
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
  return <div className="shot-editor">
    <p className="field-help">{t('Describe each shot in order. The video duration covers all shots together.')}</p>
    {shots.map((shot, index) => {
      const title = t('Shot {{number}}', { number: index + 1 })
      return <section className="shot-card" key={index} aria-label={title}>
        <div className="shot-heading">
          <label htmlFor={'scene-' + index}>{title}</label>
          <button type="button" aria-label={t('Move shot up')} disabled={!index} onClick={() => move(index, index - 1)}><ArrowUp size={16}/></button>
          <button type="button" aria-label={t('Move shot down')} disabled={index === shots.length - 1} onClick={() => move(index, index + 1)}><ArrowDown size={16}/></button>
          {shots.length > 2 && <button type="button" aria-label={t('Remove shot')}
            onClick={() => change({ ...draft, shots: shots.filter((_, i) => i !== index) })}><Trash2 size={15}/></button>}
        </div>
        {index > 0 && <div className="shot-transitions" role="group" aria-label={t('Transition')}>
          {(Object.keys(transitions) as Shot['transition'][]).map(key => <button key={key} type="button"
            aria-pressed={shot.transition === key} onClick={() => update(index, { transition: key })}>{t(transitions[key])}</button>)}
        </div>}
        <textarea id={'scene-' + index} rows={3} required maxLength={16000} value={shot.text}
          placeholder={index ? t('A close-up shows her hand turning the key.') : t('A wide shot shows a woman approaching a door.')}
          onChange={event => update(index, { text: event.target.value })} />
      </section>
    })}
    {shots.length < 4 && <button type="button" className="small-button"
      onClick={() => change({ ...draft, shots: [...shots, newShot()] })}><Plus size={15}/>{t('Add shot')}</button>}
    <button type="button" className="prompt-example" onClick={() => change({ enabled: true,
      shots: [newShot(t('A wide shot shows a woman approaching a door.')), newShot(t('A close-up shows her hand turning the key.'))],
      sound: t('Soft music continues as the door clicks open.'),
    })}>
      <strong>{t('Use this example')}</strong>
      {t('A wide shot shows a woman approaching a door.')} {t('A close-up shows her hand turning the key.')}
    </button>
    <label className="field">{t('Sound across shots (optional)')}
      <textarea rows={2} maxLength={16000} value={draft.sound} placeholder={t('Soft music continues as the door clicks open.')}
        onChange={event => change({ ...draft, sound: event.target.value })} />
    </label>
  </div>
}
