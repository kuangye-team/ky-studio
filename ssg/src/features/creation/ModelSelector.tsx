import { useTranslation } from '../../shared/i18n'
import ChoiceGroup from '../../shared/ui/ChoiceGroup'
import { creationOperations, defaultWeights, defaultWorkflow, modes } from './modes'
import type { Workflow, WorkflowOption } from './types'
import {
  Eraser, Expand, Film, Images, Maximize, Palette, Shirt, SlidersHorizontal, Sparkles,
  Speech, StepBack, StepForward, UserRoundCog, Waves,
} from 'lucide-react'
import imageCatalog from '../../../../shared/business/image_scenes.json'
import { methodCandidates, modelOptions, sameModel, sizeOptions } from './modelSelection'

export function ModelChoices({
  label,
  value,
  options,
  choose,
  wrap = false,
}: {
  label: string
  value?: string
  options: { id: string; name: string }[]
  choose: (id: string) => void
  wrap?: boolean
}) {
  if (options.length === 1 && options[0].id === value) {
    return <dl className="model-choices fixed-choice">
      <dt className="field-label">{label}</dt>
      <dd>{options[0].name}</dd>
    </dl>
  }
  return <ChoiceGroup
    className={wrap ? 'model-choices wrapped-choices' : 'model-choices'}
    variant={wrap ? 'tiles' : 'segments'}
    label={label} options={options} value={value} onChange={choose}
  />
}

type SelectorProps = {
  workflows: WorkflowOption[]
  selected?: Workflow
  choose: (id: string) => void
}

function matchingWeights(versions: WorkflowOption[], selected: Workflow) {
  const bit = selected.files[0]?.bit
  return versions.find(w => w.spec_id === selected.spec_id)
    ?? versions.find(w => bit && w.preferred_for_bit === bit)
    ?? versions.find(defaultWeights)
}

function RecipeChoices({ workflows, selected, choose, field, label }: SelectorProps & {
  field: 'quality' | 'output_fps'
  label: string
}) {
  const { t } = useTranslation()
  if (!selected?.[field]) return null
  const candidates = workflows.filter(w => w[field] && (field !== 'output_fps' || w.quality === selected.quality))
  const ids = [...new Set(candidates.map(w => String(w[field])))]
  if (ids.length < 2) return null
  return <ModelChoices label={label} value={String(selected[field])}
    options={ids.map(id => ({ id, name: field === 'output_fps' ? id + ' FPS' : t(id) }))}
    choose={id => {
      const next = matchingWeights(candidates.filter(w => String(w[field]) === id), selected)
      if (next) choose(next.id)
    }} />
}

const methodIcons: Record<string, typeof Film> = {
  text_to_speech: Speech, text_to_audio: Waves,
  first_frame: StepBack, last_frame: StepForward, first_last_frame: Images,
  edit: SlidersHorizontal, outfit: Shirt, replace: UserRoundCog, colorize: Palette, outpaint: Expand,
  edit_video: SlidersHorizontal, replace_subject: UserRoundCog,
  change_outfit: Shirt, erase: Eraser, extend_video: Film, restore: Sparkles, upscale: Maximize,
}
const imageMethods = Object.entries(imageCatalog.scenes).map(([id, scene]) => [id, scene.name] as const)

export function MethodSelector({ workflows, selected, method, choose }: {
  workflows: WorkflowOption[]
  selected: Workflow
  method: string
  choose: (id: string, method: string) => void
}) {
  const { t } = useTranslation()
  const label = {
    image: 'How to modify the original image',
    video: selected.mode === 'i2v' ? 'Layout' : 'How to modify the original clip',
    audio: 'Creation method',
  }[selected.kind]
  const { operations } = modes.find(m => m.id === selected.mode)!
  const methods = selected.mode === 'i2i' ? imageMethods
    : (creationOperations[selected.mode] ?? Object.keys(operations)).map(id => [id, operations[id]] as const)
  const options = methods.flatMap(([id, name]) => {
    const candidates = methodCandidates(workflows, selected, id)
    if (!name || !candidates.length) return []
    const Icon = methodIcons[id] ?? SlidersHorizontal
    return [{ id, name: t(name), icon: <Icon size={17} aria-hidden="true" />, candidates }]
  })
  return <ChoiceGroup
    className={'model-choices creation-methods' + (options.length > 2 ? ' multi-row' : '')}
    variant="tiles"
    label={t(label)}
    options={options}
    value={method}
    onChange={id => {
      const candidates = options.find(option => option.id === id)!.candidates
      const next = sameModel(candidates[0], selected) ? matchingWeights(candidates, selected) : defaultWorkflow(candidates)
      if (next) choose(next.id, id)
    }}
  />
}

export function OperationSelector({ workflows, selected, choose }: SelectorProps) {
  const { t } = useTranslation()
  if (!selected || selected.mode === 'r2v') return null
  const { version } = modelOptions(workflows, selected)
  const operations = new Map(version.map(w => [w.operation, w.operation_label]))
  const label = selected.kind === 'audio' ? t('Creation method') : t('Layout')
  if (operations.size < 2) return null
  return <ModelChoices
      label={label}
      value={selected.operation}
      options={Array.from(operations, ([id, name]) => ({ id, name: t(name) }))}
      choose={(operation) => {
        const next = matchingWeights(version.filter(w => w.operation === operation), selected)
        if (next) choose(next.id)
      }}
    />
}

type ModelSelectorProps = SelectorProps & {
  preferredOperation?: string
  voiceOptions?: NonNullable<Workflow['voice_model']>['options']
  chooseVoice: (id: string, version: string) => void
}

export function ModelSelector({
  workflows,
  selected,
  preferredOperation,
  voiceOptions,
  chooseVoice,
  choose,
}: ModelSelectorProps) {
  const { t } = useTranslation()
  const operation = selected?.operation ?? preferredOperation
  const families = new Map(workflows.map(w => [w.family_id, t(w.family_name)]))
  const family = workflows.filter(w => w.family_id === selected?.family_id)
  const names = new Set(family.map(w => w.model_name))
  const { model, recipes } = modelOptions(family, selected)
  const sizes = new Set(model.map(w => w.model_parameters))
  const voice = selected?.voice_model
  function chooseFirst(models: WorkflowOption[]) {
    const next = defaultWorkflow(models, operation) ?? defaultWorkflow(models)
    if (next) choose(next.id)
  }
  return (
    <>
      <ModelChoices
        label={t('Model Family')}
        wrap
        value={selected?.family_id}
        options={Array.from(families, ([id, name]) => ({ id, name }))}
        choose={id => chooseFirst(workflows.filter(w => w.family_id === id))}
      />
      {selected && <ModelChoices
        label={t('Model Name')}
        value={selected.model_name}
        options={Array.from(names, id => ({ id, name: t(id) }))}
        choose={id => chooseFirst(family.filter(w => w.model_name === id))}
      />}
      {voice ? <ModelChoices
        label={t('Model Parameters')}
        value={voice.value}
        options={(voiceOptions?.length ? voiceOptions : voice.options).map(option =>
          ({ id: option.value, name: option.model_parameters }))}
        choose={value => chooseVoice(voice.id, value)}
      /> : selected?.model_parameters && <ModelChoices
        label={t('Model Parameters')}
        value={selected.model_parameters}
        options={Array.from(sizes, id => ({ id, name: t(id) }))}
        choose={id => {
          const next = matchingWeights(sizeOptions(model, id, selected.operation), selected)
          if (next) choose(next.id)
        }}
      />}
      <RecipeChoices field="quality" label={t('Video quality')} workflows={recipes} selected={selected} choose={choose} />
      <RecipeChoices field="output_fps" label={t('Frame rate')} workflows={recipes} selected={selected} choose={choose} />
    </>
  )
}
