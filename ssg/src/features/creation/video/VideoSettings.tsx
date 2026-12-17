import type { useVideoSize } from './useVideoSize'
import { choicesFor, inputProps } from '../parameterSchema'
import { useTranslation } from '../../../shared/i18n'
import { ChevronDown, Link2 } from 'lucide-react'
import { useState } from 'react'
import { ModelChoices } from '../ModelSelector'
import { editDimensions, linkedSize, validEditSize } from './scenes'
import type { Workflow } from '../types'

type Values = Record<string, number | string>
type Props = { workflow: Workflow; values: Values; update: (values: Values) => void }

export function videoPreview(workflow: Workflow | undefined, values: Values) {
  if (workflow?.kind !== 'video') return values
  if (workflow.edit_video) return { ...values, duration: 0 }
  const size = workflow.resolution_presets?.find(p => p.tier === values.resolution && (p.value ?? p.name) === values.aspect_ratio)
  return {
    ...values,
    ...(size ? { width: size.width, height: size.height } : {}),
    ...(workflow.frame_rate && values.frames ? { duration: Number((Number(values.frames) / workflow.frame_rate).toFixed(2)) } : {}),
  }
}

function VideoDuration({ workflow, values, update }: Props) {
  const { t } = useTranslation()
  const [editing, setEditing] = useState<string>()
  const fps = workflow.frame_rate
  const frames = workflow.parameter_schema.frames
  // Video latents include the first frame at time zero.
  const seconds = (count: number) => Number((Math.max(1, count - 1) / (fps || 1)).toFixed(3))
  if (fps && frames?.type !== 'string' && frames?.max) {
    const last = frames.min + Math.floor((frames.max - frames.min) / frames.step) * frames.step
    const duration = seconds(Number(values.frames))
    return <div className="field">
      <label className="field-label" htmlFor="video-duration">{t('Video duration (seconds)')}</label>
      <input type="number" id="video-duration" required min={seconds(frames.min)} max={seconds(last)} step="any"
        value={editing ?? duration} onChange={event => {
          const input = event.currentTarget
          setEditing(input.value)
          if (input.validity.valid) {
            const count = frames.min + Math.round((input.valueAsNumber * fps + 1 - frames.min) / frames.step) * frames.step
            update({ frames: Math.max(frames.min, Math.min(last, count)) })
          }
        }} onBlur={event => { if (event.currentTarget.validity.valid) setEditing(undefined) }} />
      <small className="field-help">{seconds(frames.min)} {t('to')} {seconds(last)} {t('seconds. Currently about')} {Number((Number(values.frames) / fps).toFixed(2))} {t('seconds, total')} {values.frames} {t('frames')}</small>
    </div>
  }
  if (!workflow.parameters.includes('duration')) return null
  const limits = workflow.parameter_schema.duration
  if (limits.type === 'string') return null
  const followsSpeech = workflow.input_slots.some(s => s.kind === 'audio')
  const label = workflow.operation === 'extend_video' ? 'Extra time (seconds)'
    : workflow.edit_video ? 'Use up to (seconds)' : 'Video duration (seconds)'
  return <div className="field">
    <label className="field-label" htmlFor="video-duration">{t(label)}</label>
    <input id="video-duration" {...inputProps(limits)}
      value={values.duration} onChange={event => update({ duration: event.target.value === '' ? '' : event.target.valueAsNumber })} />
    {limits?.max && <small className="field-help">{limits.min} {t('to')} {limits.max} {t('seconds.')}</small>}
    {limits?.min === 0 && !followsSpeech && <small className="field-help">
      {workflow.default_clip_frames ? t('Enter 0 to use the {{workflowDefault_clip_frames}} frame at the start.', { workflowDefault_clip_frames: workflow.default_clip_frames }) : t('Enter 0 to use the entire video.')}
      {t('Shorter media is processed based on actual duration.')}
    </small>}
  </div>
}
function EditSize({ workflow, values, update, source }: Props & { source?: ReturnType<typeof useVideoSize> }) {
  const { t } = useTranslation()
  const limits = workflow.edit_video!
  const [draft, setDraft] = useState<{ axis: 'width' | 'height'; text: string }>()
  const size = source && editDimensions(source.width, source.height, limits, values)
  const max = source && editDimensions(source.width, source.height, limits, { edit_size: 'maximum' })
  const invalid = source && size && max && !validEditSize(source, max, size)
  const sizes = [{ id: 'original', name: t('Keep original video size') }, { id: 'maximum', name: t('Scale to maximum') }]
  if (source) sizes.push({ id: 'custom', name: t('Custom size') })
  return <div className="edit-size">
    <ModelChoices label={t('Video size')} value={String(values.edit_size)} options={sizes}
      choose={id => {
        setDraft(undefined)
        update({ edit_size: id, edit_width: id === 'custom' ? size!.width : 0, edit_height: id === 'custom' ? size!.height : 0 })
      }} />
    {source && size && max && <>
      <div className="video-dimensions">
        {(['width', 'height'] as const).map(axis => <label key={axis}>
          <span>{axis === 'width' ? t('Width') : t('Height')}</span>
          <input type="number" min={2} max={max[axis]} step={2} required inputMode="numeric"
            value={draft?.axis === axis ? draft.text : size[axis]}
            onChange={event => {
              const { value, valueAsNumber } = event.currentTarget
              setDraft({ axis, text: value })
              if (Number.isFinite(valueAsNumber)) update({ edit_size: 'custom', ...linkedSize(source, max, axis, valueAsNumber) })
            }}
            onBlur={() => setDraft(undefined)} />
        </label>)}
        <Link2 size={16} aria-label={t('Aspect ratio locked')} />
      </div>
      <small className="field-help" aria-live="polite">{t('Original {{w}} × {{h}} · Maximum {{x}} × {{y}} px. Proportions stay locked.',
        { w: source.width, h: source.height, x: max.width, y: max.height })}</small>
      {(invalid || (draft && Number(draft.text) > max[draft.axis])) &&
        <small className="inline-message" role="alert">{t('Keep the original video proportions and stay within the size limit.')}</small>}
    </>}
    <small className="field-help">
      {!source && t('Add a video to set its width and height.') + ' '}
      {limits.frames ? t('Use the first {{seconds}} seconds or {{frames}} frames, whichever comes first.', limits)
        : t('Use up to the first {{seconds}} seconds of each clip.', limits)}
    </small>
  </div>
}

export default function VideoSettings({ workflow, values, update, source }: Props & { source?: ReturnType<typeof useVideoSize> }) {
  const { t } = useTranslation()
  const all = workflow.resolution_presets
  if (!all?.length && workflow.parameters.includes('duration')) return <>
    {workflow.edit_video && <EditSize key={source?.url} workflow={workflow} values={values} update={update} source={source} />}
    <VideoDuration workflow={workflow} values={values} update={update} />
  </>
  if (!all?.length) return <p className="field-help">
    {workflow.hint && workflow.prompt_required === false && !workflow.optional_prompt && t(workflow.hint) + ' '}
    {t('Duration and aspect ratio follow the original video.')}
  </p>
  const sizes = workflow.parameters.includes('width')
  const match = all.find(p => sizes ? p.width === values.width && p.height === values.height :
    (p.value ?? p.name) === values.aspect_ratio && p.tier === values.resolution)
  const tier = sizes ? match?.tier : values.resolution
  const presets = all.filter(p => p.tier === (tier ?? 'small'))
  const levels = all.filter(p => p.name === (match?.name ?? '16:9'))
  return <>
    <ModelChoices label={t('Resolution')} value={String(tier)}
      options={levels.map(p => ({ id: p.tier!, name: values.aspect_ratio === 'source'
        ? t(p.tier === 'small' ? 'Standard' : 'High definition') : `${p.width} × ${p.height}` }))}
      choose={id => {
        const p = levels.find(p => p.tier === id)!
        update(sizes ? { width: p.width, height: p.height } : { resolution: id })
      }} />
    <div className="field">
      <span className="field-label">{t('Aspect ratio')}</span>
      <div className="ratio-row" role="group" aria-label={t('Aspect ratio')}>
        {choicesFor(workflow, 'aspect_ratio')?.includes('source') && <button type="button"
          className={values.aspect_ratio === 'source' ? 'selected' : ''} aria-pressed={values.aspect_ratio === 'source'}
          onClick={() => update({ aspect_ratio: 'source' })}>{t('Follow media')}</button>}
        {presets.map(p => {
          const ratio = p.value ?? p.name
          const selected = sizes ? values.width === p.width && values.height === p.height : values.aspect_ratio === ratio
          return <button key={p.name} type="button" className={selected ? 'selected' : ''} aria-pressed={selected}
            onClick={() => update(sizes ? { width: p.width, height: p.height } : { aspect_ratio: ratio })}>
            <i style={{ aspectRatio: String(p.width / p.height) }} />{t(p.name)}
          </button>
        })}
      </div>
      {values.aspect_ratio !== 'source' && <small className="field-help">{t('Image dimensions will align per model requirements.')}</small>}
      {sizes && <details className="custom-size">
        <summary>{t('Custom size')} <span>{values.width} × {values.height}</span><ChevronDown size={14} /></summary>
        <div className="param-grid">{['width', 'height'].map(key => {
          return <label key={key}><span>{key === 'width' ? t('Width') : t('Height')}</span>
            <input {...inputProps(workflow.parameter_schema[key])} value={values[key]}
              onChange={event => update({ [key]: event.target.value === '' ? '' : event.target.valueAsNumber })} />
          </label>
        })}</div>
      </details>}
    </div>
    <VideoDuration workflow={workflow} values={values} update={update} />
  </>
}
