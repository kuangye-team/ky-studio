import { choicesFor } from '../parameterSchema'
import { useEffect, useState } from 'react'
import { ModelChoices } from '../ModelSelector'
import { useTranslation } from '../../../shared/i18n'
import type { Workflow } from '../types'
import { editDimensions, type Size } from './size'
import catalog from '../../../../../shared/business/image_scenes.json'

type Values = Record<string, string | number>
type Props = { workflow: Workflow; values: Values; update: (key: string, value: string) => void }
type Scene = { example: string; pair_example?: string }
const profiles: Record<string, { step: number; examples?: Record<string, string> }> = catalog.profiles
const scenes: Record<string, Scene> = catalog.scenes

export function imageExample(series: string, scene: string, count: number) {
  const entry = scenes[scene]
  const example = profiles[series]?.examples?.[scene]
  return example ?? (count > 1 && entry.pair_example ? entry.pair_example : entry.example)
}

export function useEditPreview(url: string | undefined, mp: number | undefined, values: Values) {
  const [source, setSource] = useState<Size & { url: string }>()
  useEffect(() => {
    if (!url) return
    const image = new Image()
    image.onload = () => setSource({ url, width: image.naturalWidth, height: image.naturalHeight })
    image.src = url
    return () => { image.onload = null }
  }, [url])
  return mp && source && source.url === url ? editDimensions(source, mp, values) : undefined
}

const directions: Record<string, string> = {
  horizontal: 'Both sides', vertical: 'Top and bottom', all: 'All sides',
  left: 'Left', right: 'Right', top: 'Top', bottom: 'Bottom',
}

export function EditSize({ workflow, values, update, size }: Props & { size?: Size }) {
  const { t } = useTranslation()
  return <div className="edit-size">
    {values.image_scene === 'outpaint' && <>
      <ModelChoices label={t('Extend the frame')} value={String(values.expand_direction)}
        options={(choicesFor(workflow, 'expand_direction') ?? []).map(id => ({ id, name: t(directions[id]) }))}
        choose={id => update('expand_direction', id)} />
      <small className="field-help">{t('Each selected side adds a quarter of the original width or height.')}</small>
    </>}
    <ModelChoices label={t('Image size')} value={String(values.edit_size)}
      options={[{ id: 'original', name: t('Keep original size') }, { id: 'maximum', name: t('Scale to maximum') }]}
      choose={id => update('edit_size', id)} />
    <small className="field-help">{t('The image keeps its proportions and fits within {{mp}} MP.', { mp: workflow.edit_mp })}</small>
    {size && <output>{size.width} × {size.height} px</output>}
  </div>
}

export function GenerationSize({ workflow, values, choose }: Pick<Props, 'workflow' | 'values'> & {
  choose: (size: Size) => void
}) {
  const { t } = useTranslation()
  const presets = workflow.resolution_presets ?? []
  const selected = presets.find(p => p.width === values.width && p.height === values.height)
  const base = presets.find(p => p.width === workflow.defaults.width && p.height === workflow.defaults.height)
  const ratios = presets.filter(p => p.mp === (selected ?? base)?.mp)
  const sizes = presets.filter(p => p.name === (selected?.name ?? '1:1'))
  return <>
    <ModelChoices label={t('Image size')} value={selected?.mp?.toString()}
      options={sizes.map(p => ({ id: String(p.mp), name: p.mp + ' MP' }))}
      choose={id => choose(sizes.find(p => String(p.mp) === id)!)} />
    <span className="field-label">{t('Aspect ratio')}</span>
    <div className="ratio-row">
      {ratios.map(p => (
        <button type="button" key={p.name} title={p.width + ' × ' + p.height}
          className={selected === p ? 'selected' : ''} aria-pressed={selected === p} onClick={() => choose(p)}>
          <i style={{ aspectRatio: String(p.width / p.height) }} />{p.name}
        </button>
      ))}
    </div>
  </>
}
