import { useQuery, useQueryClient } from '@tanstack/react-query'
import { commit, queryError } from '../../shared/api/query'
import { localizeMessage, useTranslation } from '../../shared/i18n'
import { LoaderCircle, ScanSearch } from 'lucide-react'
import { useState } from 'react'
import { api, post } from '../../shared/api/client'
import type { Instance } from '../instances/types'
import type { VoiceModelPackage } from './types'
import type { Workflow } from '../creation/types'
import { modelSize } from '../../shared/utils/format'
import { Select } from '../../shared/ui'
import WorkflowModelCompletion from './WorkflowModelCompletion'

export default function VoiceModelFiles({ instance, workflow, options, value, choose, refresh, open, setOpen }: {
  instance: Instance
  workflow: Workflow
  options: NonNullable<Workflow['voice_model']>['options']
  value: string
  choose: (version: string) => void
  refresh: () => void
  open: boolean
  setOpen: (open: boolean) => void
}) {
  const { t } = useTranslation()
  const voice = workflow.voice_model!
  const [picked, setPicked] = useState('')
  const versions = options.length ? options : voice.options
  const files = versions.flatMap(version => version.artifacts.map(file => ({ ...file, version })))
  const selected = files.find(file => file.id === picked && file.version.value === value)
    ?? files.find(file => file.version.value === value)
  const client = useQueryClient()
  const endpoint = '/instances/' + encodeURIComponent(instance.id) + '/model-files/check'
  const artifactId = selected?.id
  const body = { workflow_id: workflow.id, file_id: voice.id, path: value, artifact_id: artifactId }
  const key = ['voice-file', endpoint, body]
  const query = useQuery({
    queryKey: key, enabled: !!artifactId, gcTime: 0,
    queryFn: async ({ signal }) => (await api<{ file: VoiceModelPackage }>(endpoint, { ...post(body), signal })).file,
  })
  const model = query.data
  const loading = query.isFetching
  const label = t('Voice model file')
  function completed() {
    if (model) commit(client, key, { ...model, exists: true })
  }
  return <div className="model-file">
    <div className="file-label"><span>{label}</span>
      <small className="file-category">models/TTS</small>
    </div>
    <div className="path-control">
      <Select fitToSpace label={label} value={artifactId || ''} options={files.map(file => ({
        value: file.id,
        group: t('Recommended Models'),
        label: <span className="model-file-option">
          <span><b>{t(file.version.label)} </b>{modelSize(file.size_bytes)}</span>
          <span>{file.name}</span>
        </span>,
        note: file.version.installed == null ? undefined : t(file.version.installed ? 'Available' : 'Needs Completion'),
      }))} onChange={id => {
        const file = files.find(item => item.id === id)!
        setPicked(id)
        choose(file.version.value)
        setOpen(file.version.installed === false)
      }} />
      <button className="check-file" type="button" aria-label={t('Check {{label}}', { label })}
        disabled={!selected || loading} onClick={() => void query.refetch()}>
        {loading ? <LoaderCircle size={14} className="spin" /> : <ScanSearch size={14} />}
        {t(loading ? 'Checking…' : 'Check')}
      </button>
    </div>
    {!options.length && <small className="field-help"><a href={workflow.documentation} target="_blank" rel="noreferrer">{t('Install or update Studio Manager to use this model.')}</a></small>}
    {!!options.length && !selected && <small className="field-help">{t('This instance does not provide the selected version. Please choose again.')}</small>}
    {model && <p className={'path-result ' + (model.exists ? 'found' : 'warning')} role="status">
      {model.exists ? t('Model is ready.') : <>
        {model.exists === null ? t('Model readiness unconfirmed for now.') : t('This version lacks model files.')}{' '}
        <button type="button" className="complete-file" onClick={() => setOpen(true)}>{t('Go to Add missing files')}</button>
      </>}
    </p>}
    {query.error && <small className="inline-message bad" role="alert">{localizeMessage(queryError(query.error), t)}</small>}
    {open && model && <WorkflowModelCompletion instance={instance} workflow={workflow} initialFileId={voice.id}
      paths={{}} voicePackage={model} close={() => { setOpen(false); refresh(); void query.refetch() }} completed={completed} />}
  </div>
}
