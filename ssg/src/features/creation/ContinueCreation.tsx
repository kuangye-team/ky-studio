import { Clapperboard, Film, Images, ImagePlus, Video } from 'lucide-react'
import { useTranslation } from '../../shared/i18n'
import { resultActions } from '../assets/assetActions'
import type { Asset } from '../assets/types'
import type { Job } from '../jobs/types'
import { themeForPrompt } from './prompt/examples'
import type { Draft } from './useCreation'
import './continue-creation.css'

const icons = { r2i: Images, i2i: ImagePlus, i2v: Clapperboard, r2v: Video, v2v: Film }

export default function ContinueCreation({ job, asset, create }: {
  job: Job
  asset: Asset
  create: (draft: Draft) => void
}) {
  const { t } = useTranslation()
  if (job.status !== 'completed' || (asset.kind !== 'image' && asset.kind !== 'video')) return null
  const exampleTheme = themeForPrompt(job.prompt)
  const original = exampleTheme && job.mode === 'i2i' && job.params.image_scene === 'edit'
    ? job.inputs.find(input => input.role === 'source_image') : undefined
  return <div className="continue-creation" role="group" aria-label={t('Create with this file')}>
    {original && <button type="button" className="small-button" onClick={() => create({
      mode: 'i2v', operation: 'first_last_frame', exampleTheme,
      inputs: [{ role: 'first_frame', asset_id: original.asset_id }, { role: 'last_frame', asset_id: asset.id }],
    })}>
      <Clapperboard size={15} aria-hidden="true" />{t('Animate the original and edit')}
    </button>}
    {resultActions[asset.kind].map(({ label, mode, operation, role }) => {
      const Icon = icons[mode]
      return <button key={operation} type="button" className="small-button" onClick={() => create({
        mode, operation, inputs: [{ role, asset_id: asset.id }], exampleTheme,
      })}>
        <Icon size={15} aria-hidden="true" />{t(label)}
      </button>
    })}
  </div>
}
