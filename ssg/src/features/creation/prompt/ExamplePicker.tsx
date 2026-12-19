import * as RadioGroup from '@radix-ui/react-radio-group'
import { ArrowDown, Cherry, TrainFront } from 'lucide-react'
import { useTranslation } from '../../../shared/i18n'
import type { PromptExample } from './examples'

export type ExampleSelection = {
  examples: PromptExample[]
  theme?: string
  select: (theme: string) => void
  apply: (example: PromptExample) => void
}

export default function ExamplePicker({ examples, theme, select, apply, disabled }: ExampleSelection & { disabled: boolean }) {
  const { t } = useTranslation()
  if (!examples.length) return null
  const current = examples.find(item => item.theme === theme) ?? examples[0]
  const stories = examples.filter(item => item.level === current.level)
  const levels = examples.filter(item => item.story === current.story)

  return <div className="prompt-ideas" role="group" aria-label={t('Prompt ideas')}>
    <div className="idea-heading">
      <RadioGroup.Root className="idea-stories" aria-label={t('Story')} orientation="horizontal"
        disabled={disabled} value={current.theme} onValueChange={select}>
        {stories.map(item => {
          const Icon = item.story === 'soda' ? Cherry : TrainFront
          return <RadioGroup.Item key={item.story} value={item.theme}>
            <Icon size={15} aria-hidden="true" />{item.title}
          </RadioGroup.Item>
        })}
      </RadioGroup.Root>
      <RadioGroup.Root className="choice-segments" aria-label={t('Prompt detail')} orientation="horizontal"
        disabled={disabled} value={current.theme} onValueChange={select}>
        {levels.map(item => <RadioGroup.Item key={item.level} value={item.theme}>{t(item.level)}</RadioGroup.Item>)}
      </RadioGroup.Root>
    </div>
    <button type="button" className="prompt-example" disabled={disabled} onClick={() => apply(current)}>
      <span aria-live="polite" aria-atomic="true">{current.text}</span>
      <strong>{t('Use this example')}<ArrowDown size={13} aria-hidden="true" /></strong>
    </button>
    {current.tip && <p className="idea-tip">{current.tip}</p>}
  </div>
}
