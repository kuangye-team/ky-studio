import { localizeMessage, useTranslation } from '../../shared/i18n'
import { ArrowRight, Clock3, Trash2, X } from 'lucide-react'
import { useState } from 'react'
import { useDeleteJob } from './queries'
import { message } from '../../shared/api/client'
import { jobLabels, isActiveJob } from './status'
import { isCreationMode, allModes, promptHint } from '../creation/modes'
import type { Job } from './types'
import { useAssetsByIds } from '../assets/queries'
import { jobReferences, parseMentions } from '../creation/references/mentions'
import { PromptContent } from '../creation/prompt/mention/MentionView'
import { OutputPreview } from '../assets/AssetPreview'
import { DialogAction, Modal } from '../../shared/ui'
import type { Draft } from '../creation/useCreation'
import ContinueCreation from '../creation/ContinueCreation'
import CancelJob from './CancelJob'
import { audioParameterLabel } from '../creation/audio/parameters'
import { JobTimes } from './JobTimes'
import { AssetDownload } from '../assets/AssetDownload'
import { LicenseNotice } from '../licenses/LicenseNotice'

export function JobModal({
  job,
  removed,
  instanceName,
  close,
  create,
}: {
  job: Job
  removed: () => void
  instanceName?: string
  close: () => void
  create: (d: Draft) => void
}) {
  const deleteJob = useDeleteJob()
  const { t } = useTranslation()
  const mode = allModes.find((item) => item.id === job.mode)
  const [confirmDelete, setConfirmDelete] = useState(false)
  const [deleting, setDeleting] = useState(false)
  const [deleteError, setDeleteError] = useState('')
  async function remove() {
    setDeleting(true)
    setDeleteError('')
    try {
      await deleteJob(job.id)
      removed()
    } catch (reason) {
      setDeleteError(message(reason))
      setDeleting(false)
    }
  }
  const negative = String(job.params.negative_prompt ?? '')
  const hasMentions = mode?.kind !== 'audio' && [job.prompt, negative].some(text => !parseMentions(text).next().done)
  const assets = useAssetsByIds(hasMentions ? job.inputs.map(input => input.asset_id) : [])
  const references = jobReferences(job.inputs, assets.data, assets.isPending)
  const voiceSettings = mode?.kind === 'audio' && job.params.speaker
  return (
    <Modal title={t('Job details')} close={close} wide>
      <div className="modal-body job-detail">
        <div className="detail-top">
          <span className={'status ' + job.status}>{t(jobLabels[job.status])}</span>
          <JobTimes job={job} />
        </div>
        {job.prompt && <div>
          <span className="field-label">{mode?.kind === 'audio' ? t(promptHint(mode, job.operation)) : t('Prompt')}</span>
          <div className="prompt-text">{hasMentions ? <PromptContent text={job.prompt} references={references} /> : job.prompt}</div>
        </div>}
        {negative && <div>
          <span className="field-label">{t('Content to avoid')}</span>
          <div className="prompt-text"><PromptContent text={negative} references={references} /></div>
        </div>}
        {mode?.kind === 'audio' && (['voice_description', 'lyrics', 'reference_text'] as const).map((key) =>
          job.params[key] ? <div key={key}>
            <span className="field-label">{t(audioParameterLabel(key))}</span>
            <p className="prompt-text">{job.params[key]}</p>
          </div> : null)}
        <div className="detail-grid">
          <div>
            <small>{t('Creation method')}</small>
            <strong>{t(job.operation_label || mode?.title || '')}</strong>
          </div>
          <div>
            <small>{t('Creation model')}</small>
            <strong>{job.model_name ? [t(job.model_name), t(job.model_parameters || ''), job.quality && t(job.quality),
              job.output_fps && job.output_fps + ' FPS',
              job.precision].filter(Boolean).join(' · ') : job.workflow_id}</strong>
          </div>
          {voiceSettings && <div>
            <small>{t('Voice')}</small>
            <strong>{voiceSettings}</strong>
          </div>}
          {job.instance_id && (
            <div>
              <small>{t('Generate instance')}</small>
              <strong>{instanceName || t('Instance removed')}</strong>
            </div>
          )}
        </div>
        {job.license && <LicenseNotice variant="output" license={job.license} />}
        {job.error && (
          <div role="alert" className="inline-message bad">
            {localizeMessage(job.error, t)}
          </div>
        )}
        {job.outputs.map((asset) => (
          <div key={asset.id}>
            <div className="preview-wrap">
              <OutputPreview asset={asset} />
            </div>
            <ContinueCreation job={job} asset={asset} create={create} />
            <AssetDownload asset={asset} work />
          </div>
        ))}
        {(job.status === 'queued' || job.status === 'running') && (
          <div className="inline-message job-progress-message">
            <Clock3 size={16} />
            <span>{t('Task progress will update automatically.')}</span>
            <CancelJob key={job.id} job={job} />
          </div>
        )}
        <div className="actions wrap">
          {isCreationMode(job.mode) && <button
            className="secondary"
            onClick={() =>
              create({
                mode: job.mode,
                prompt: job.prompt,
                inputs: job.inputs,
                operation: job.operation,
                params: job.params,
                workflow_id: job.workflow_id,
                file_paths: job.file_paths,
                instance_id: job.instance_id ?? undefined,
              })
            }
          >
            {t('Use same settings')}
            <ArrowRight size={15} />
          </button>}
          {!isActiveJob(job) && <DialogAction icon={Trash2} className="text-button danger push" busy={deleting}
            onClick={() => confirmDelete ? void remove() : setConfirmDelete(true)}>
            {t(confirmDelete ? 'Confirm deletion' : 'Delete job')}
          </DialogAction>}
          {confirmDelete && <DialogAction icon={X} className="text-button" disabled={deleting}
            onClick={() => setConfirmDelete(false)}>{t('Cancel')}</DialogAction>}
        </div>
        {confirmDelete && <p className="inline-message">{t('Delete this job from history? Your media will stay in the library.')}</p>}
        {deleteError && <p role="alert" className="inline-message bad">{localizeMessage(deleteError, t)}</p>}
      </div>
    </Modal>
  )
}
