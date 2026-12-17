import * as RadioGroup from '@radix-ui/react-radio-group'
import { useId, type ReactNode } from 'react'

type Props = {
  label: string
  options: { id: string; name: string; icon?: ReactNode }[]
  value?: string
  onChange: (id: string) => void
  variant?: 'segments' | 'tiles'
  className?: string
}

export default function ChoiceGroup({ label, options, value, onChange, variant = 'segments', className }: Props) {
  const id = useId()
  const group = variant === 'tiles' ? 'choice-tiles' : 'choice-segments'
  return (
    <div className={className}>
      <span className="field-label" id={id}>{label}</span>
      <RadioGroup.Root
        aria-labelledby={id}
        className={`ui:min-w-0 ui:max-w-full ${group}`}
        value={value ?? null}
        onValueChange={onChange}
      >
        {options.map(({ id, name, icon }) => (
          <RadioGroup.Item key={id} value={id}>
            {icon}
            <span className="ui:wrap-anywhere">{name}</span>
          </RadioGroup.Item>
        ))}
      </RadioGroup.Root>
    </div>
  )
}
