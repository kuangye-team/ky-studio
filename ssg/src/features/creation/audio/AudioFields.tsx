import { choicesFor, inputProps } from '../parameterSchema'
import { useTranslation } from '../../../shared/i18n'
import type { Workflow } from '../types'
import { Select } from '../../../shared/ui'
import { audioParameterLabel, isAudioSetting, isAudioTextField } from './parameters'

const placeholders: Record<string, string> = {
  voice_description: 'For instance, a warm middle-aged female voice, speaking slowly, as if telling a story to a friend.',
  reference_text: 'Write down what is said in the reference recording here.',
  lyrics: 'Write the lyrics you want to sing here. Use [Verse] and [Chorus] to mark verses and choruses.',
}
type Props = {
  workflow: Workflow
  values: Record<string, string | number>
  update: (key: string, value: string | number) => void
}

export function AudioContent({ workflow, values, update }: Props) {
  const { t } = useTranslation()
  return workflow.parameters.filter(isAudioTextField).map((key) => {
    const rule = workflow.parameter_schema[key]
    if (rule.type !== 'string') return null
    const { required, max_length: maxLength } = rule
    const example = key === 'voice_description' && workflow.operation === 'voice_clone'
      ? 'For example, speak a little slower and sound more cheerful.'
      : placeholders[key]
    return <label className="field" key={key}>
      <span className="field-label">{t(audioParameterLabel(key))}{required ? '' : t(' (optional)')}</span>
      <textarea
        value={values[key] ?? ''} rows={key === 'lyrics' ? 5 : 2}
        required={required} maxLength={maxLength}
        placeholder={t(example)}
        onChange={(e) => update(key, e.target.value)}
      />
    </label>
  })
}

export default function AudioFields({ workflow, values, update }: Props) {
  const { t, locale } = useTranslation()
  const languages = new Intl.DisplayNames(locale, { type: 'language' })
  return (
    <div className="audio-settings">
      {workflow.parameters.filter(isAudioSetting).map((key) => {
        const value = values[key] ?? ''
        const label = t(audioParameterLabel(key, workflow))
        const options = choicesFor(workflow, key)
        const descriptions = workflow.choice_descriptions?.[key]
        const rule = workflow.parameter_schema[key]
        return <div className="field" key={key}>
          <label className="field-label" htmlFor={'audio-param-' + key}>{label}</label>
          {options ? <Select fitToSpace id={'audio-param-' + key} label={label}
            value={String(value)} onChange={(next) => update(key, next)}
            placeholder={t('Select {{label}}', { label })}
            options={options.map((item) => {
              const description = descriptions?.[item]
              return {
                value: item,
                label: key === 'language'
                  ? (item === 'unknown' ? t('Unspecified') : languages.of(item) || item)
                  : item,
                note: description ? t(description) : undefined,
              }
            })} />
          : <input id={'audio-param-' + key}
            {...inputProps(rule)} value={value}
            onChange={e => update(key, rule.type === 'string' || e.target.value === ''
              ? e.target.value : e.target.valueAsNumber)}
          />}
        </div>
      })}
    </div>
  )
}
