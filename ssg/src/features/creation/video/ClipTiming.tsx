import { inputProps } from '../parameterSchema'
import { useRef, useState } from 'react'
import { useTranslation } from '../../../shared/i18n'
import type { Asset } from '../../assets/types'
import type { Workflow } from '../types'

type Values = Record<string, number | string>

export default function ClipTiming({ workflow, source, values, update }: {
  workflow: Workflow
  source?: Asset
  values: Values
  update: (changes: Values) => void
}) {
  const { t } = useTranslation()
  const video = useRef<HTMLVideoElement>(null)
  const [ready, setReady] = useState(false)
  const key = 'frame_time'
  const time = Number(values[key])

  function usePosition() {
    const player = video.current
    if (!player) return
    player.pause()
    const position = Number(player.currentTime.toFixed(2))
    update({ [key]: position })
    const canvas = document.createElement('canvas')
    canvas.width = player.videoWidth
    canvas.height = player.videoHeight
    const context = canvas.getContext('2d')
    if (!context) return
    context.drawImage(player, 0, 0)
    canvas.toBlob(blob => {
      if (!blob) return
      const link = document.createElement('a')
      link.download = 'frame-' + position + 's.png'
      link.href = URL.createObjectURL(blob)
      link.click()
      setTimeout(() => URL.revokeObjectURL(link.href), 10000)
    })
  }

  return <div className="field">
    {source && <>
      <video ref={video} src={source.url} aria-label={t('Original video')} controls playsInline preload="auto"
        style={{ width: '100%', maxHeight: '15rem', background: 'black', borderRadius: 8 }}
        onLoadedMetadata={event => { if (time < event.currentTarget.duration) event.currentTarget.currentTime = time }}
        onLoadedData={() => setReady(true)} />
      <button className="small-button" type="button" disabled={!ready} onClick={usePosition}>
        {t('Save this frame and use its time')}
      </button>
    </>}
    <label className="field-label" htmlFor="clip-position">
      {t('Edited frame time (seconds)')}
    </label>
    <input id="clip-position" {...inputProps(workflow.parameter_schema[key])}
      value={values[key]} onChange={event => {
        const value = event.target.valueAsNumber
        update({ [key]: event.target.value === '' ? '' : value })
        if (video.current && Number.isFinite(value) && value >= 0) video.current.currentTime = value
      }} />
  </div>
}
