import { localizeMessage, useTranslation } from '../../shared/i18n'
import { ArrowRight, Clock3, Code2, Copy, Film, Image as ImageIcon, Layers, Music2, Scan, ScanEye } from 'lucide-react'
import { useId, useRef, useState, type CSSProperties, type Ref } from 'react'
import { formatDate } from '../../shared/utils/format'
import { jobLabels } from '../jobs/status'
import { kinds, type Asset, type Kind } from '../assets/types'
import type { Job, JobPayload, JobSummary } from '../jobs/types'
import { useJobs } from '../jobs/queries'
import { JobPageNotice } from '../jobs/JobPageNotice'
import { Pager } from '../../shared/ui/Pager'
import type { Mode } from './types'
import type { Draft } from './useCreation'
import ContinueCreation from './ContinueCreation'
import { Preview, Thumb } from '../assets/Preview'
import { OutputPreview } from '../assets/AssetPreview'
import { Empty } from '../../shared/ui'
import CancelJob from '../jobs/CancelJob'
import { LicenseNotice } from '../licenses/LicenseNotice'
import './result-panel.css'

type Params = Record<string, string | number>
const tabs = [
  { key: 'preview', label: 'Preview', icon: ScanEye },
  { key: 'works', label: 'Works', icon: Layers },
  { key: 'api', label: 'API', icon: Code2 },
] as const
export type ResultTab = (typeof tabs)[number]['key']

function RequestDetails({ body }: { body: JobPayload }) {
  const { t } = useTranslation()
  const url = location.origin + '/api/v1/jobs'
  const json = JSON.stringify(body, null, 2)
  const [feedback, setFeedback] = useState<{ value: string; message: string }>()
  async function copy(value: string) {
    try {
      await navigator.clipboard.writeText(value)
      setFeedback({ value, message: 'Copied' })
    } catch {
      setFeedback({ value, message: 'Select the text and copy it manually.' })
    }
  }
  return <div className="request-details">
    <section>
      <div className="request-heading">
        <h3>{t('Request URL')} <code className="request-method">POST</code></h3>
        <button type="button" className="small-button" onClick={() => void copy(url)}>
          <Copy size={14} />{t('Copy URL')}
        </button>
      </div>
      <small role="status">{feedback?.value === url && t(feedback.message)}</small>
      <code className="request-code request-endpoint">{url}</code>
    </section>
    <section>
      <h3>{t('Request headers')}</h3>
      <code className="request-code">{'Content-Type: application/json\nAuthorization: Bearer <YOUR_TOKEN>'}</code>
    </section>
    <section>
      <div className="request-heading">
        <h3>{t('Request parameters')}</h3>
        <button type="button" className="small-button" onClick={() => void copy(json)}>
          <Copy size={14} />{t('Copy parameters')}
        </button>
      </div>
      <small role="status">{feedback?.value === json && t(feedback.message)}</small>
      <pre className="request-code">{json}</pre>
    </section>
  </div>
}

function aspectLabel(width: number, height: number) {
  let a = width
  let b = height
  while (b > 0) [a, b] = [b, a % b]
  return `${width / a}:${height / a}`
}

function ResultPreview({ kind, params, presets, job, submitting, openJob, create }: {
  kind: Kind
  params: Params
  presets?: { name: string; width: number; height: number }[]
  job?: Job
  submitting: boolean
  openJob: (job: JobSummary) => void
  create: (draft: Draft) => void
}) {
  const { t } = useTranslation()
  const Icon = kind === 'audio' ? Music2 : kind === 'video' ? Film : ImageIcon
  const asset = job?.status === 'completed' ? job.outputs[0] : undefined
  const license = asset?.license ?? job?.license
  const [measured, setMeasured] = useState<{ id: string; width: number; height: number }>()
  const size = measured && measured.id === asset?.id ? measured : params
  const width = Number(size.width)
  const height = Number(size.height)
  const hasDimensions = kind !== 'audio' && Number.isSafeInteger(width) && width > 0
    && Number.isSafeInteger(height) && height > 0
  const ratio = hasDimensions && (presets?.find(r => r.width === width && r.height === height)?.name
    || aspectLabel(width, height))
  const duration = Number(params.duration)
  const frames = Number(params.frames)
  const active = job?.status === 'queued' || job?.status === 'running'
  const step = job?.status === 'running' ? job.step_progress : undefined
  const percent = step && Number.isFinite(step.value) && Number.isFinite(step.max) && step.max > 0
    ? Math.round(100 * Math.min(1, Math.max(0, step.value / step.max))) : undefined
  const placeholder = <div className="result-placeholder">
    <span className="result-placeholder-symbol" aria-hidden="true"><Icon size={25} /></span>
    <span>{t('{{kind}} preview', { kind: t(kinds[kind]) })}</span>
  </div>

  return <>
    <div className={'result-stage' + (asset ? ' has-output' : '')} data-kind={kind}
      style={hasDimensions ? { '--preview-ratio': width / height } as CSSProperties : undefined}>
      <div className="result-fit">
        {asset ? (
          <OutputPreview asset={asset} onDimensions={(w, h) => setMeasured({ id: asset.id, width: w, height: h })} />
        ) : hasDimensions ? (
          <div className="result-sheet">
            {placeholder}
          </div>
        ) : placeholder}
      </div>
    </div>
    <div className="result-info">
      <div className="result-metadata">
        {hasDimensions ? <><Scan size={15} aria-hidden="true" /><strong>{width} × {height} px</strong><span>{ratio}</span></>
          : <strong>{kind === 'audio' ? t('Audio Preview') : params.aspect_ratio === 'source' ? t('Follow Media Aspect Ratio') : t('Determine image size by model')}</strong>}
        {duration > 0 ? <span>{duration} {t('seconds')}</span> : frames > 0 && <span>{frames} {t('frames')}</span>}
      </div>
      <div className="result-status-line">
        <span role="status" className={'result-status ' + (submitting ? 'queued' : job?.status || '')}>
          <i aria-hidden="true" />
          {submitting ? t('Submitting') : job ? t(jobLabels[job.status]) : t('Waiting for generation')}
        </span>
        {active && job && <CancelJob key={job.id} job={job} />}
        {job && <button className="text-button" onClick={() => openJob(job)}>{t('Job details')}<ArrowRight size={13} /></button>}
      </div>
    </div>
    {asset && license && <LicenseNotice variant="output" license={license} />}
    {asset && job && <ContinueCreation job={job} asset={asset} create={create} />}
    {active && !submitting && <div className="result-progress">
      {percent !== undefined && <div className="result-progress-label"><span>{t('Current Step')}</span><strong>{percent}%</strong></div>}
      <progress className="generation-progress" aria-label={percent !== undefined ? t('Current Step Progress') : t('Generation Progress')}
        value={percent} max={100} />
    </div>}
    {job?.status === 'failed' && job.error && <p className="result-error">{localizeMessage(job.error, t)}</p>}
  </>
}

function Work({ asset, job, openJob }: { asset: Asset; job: JobSummary; openJob: (job: JobSummary) => void }) {
  const { t, locale } = useTranslation()
  const name = job.prompt || asset.name
  return <article className="result-work">
    {asset.kind === 'image'
      ? <button className="result-work-cover" onClick={() => openJob(job)} aria-label={t('View result: ') + name}>
          <Thumb asset={asset} />
        </button>
      : <Preview asset={asset} />}
    <button className="result-work-caption" onClick={() => openJob(job)}>
      <strong title={name}>{name}</strong><small>{formatDate(job.created_at, locale)}</small>
    </button>
  </article>
}

export default function ResultPanel({ panelRef, kind, params, presets, mode, previewJob, submitting, tab, setTab,
  openJob, openJobs, requestBody, create }: {
  panelRef: Ref<HTMLElement>
  kind: Kind
  params: Params
  presets?: { name: string; width: number; height: number }[]
  mode: Mode
  previewJob?: Job
  submitting: boolean
  requestBody?: JobPayload
  tab: ResultTab
  setTab: (tab: ResultTab) => void
  openJob: (job: JobSummary) => void
  openJobs: () => void
  create: (draft: Draft) => void
}) {
  const { t } = useTranslation()
  const id = useId()
  const [offset, setOffset] = useState(0)
  const worksPanel = useRef<HTMLDivElement>(null)
  function changePage(next: number) {
    setOffset(next)
    worksPanel.current?.scrollTo({ top: 0 })
  }
  const limit = tab === 'works' ? 12 : 5
  const history = useJobs({
    mode, status: 'completed', with_outputs: true, limit, offset: tab === 'works' ? offset : 0,
  }, tab !== 'api')
  const works = history.data?.items.flatMap(job => job.outputs.map(asset => ({ job, asset }))) ?? []
  const recent = works.filter(({ asset }) => asset.id !== previewJob?.outputs[0]?.id).slice(0, 4)
  return <aside ref={panelRef} className="result-panel" aria-label={t('Generation results')} tabIndex={-1}>
    <div className="result-heading">
      <div role="tablist" aria-label={t('Generation results')} className="result-tabs" onKeyDown={e => {
        if (!['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(e.key)) return
        e.preventDefault()
        const index = tabs.findIndex(item => item.key === tab)
        const next = e.key === 'Home' ? 0 : e.key === 'End' ? tabs.length - 1
          : (index + (e.key === 'ArrowRight' ? 1 : -1) + tabs.length) % tabs.length
        setTab(tabs[next].key)
        e.currentTarget.querySelectorAll('button')[next].focus()
      }}>
        {tabs.map(({ key, label, icon: Icon }) => <button key={key} role="tab" id={id + '-' + key}
          aria-controls={id + '-' + key + '-panel'} aria-selected={tab === key}
          tabIndex={tab === key ? 0 : -1} onClick={() => setTab(key)}>
          <Icon size={16} aria-hidden="true" />{t(label)}
        </button>)}
      </div>
      <button className="result-history" aria-label={t('Job history')} onClick={openJobs}><Clock3 size={15} /><span>{t('Job History')}</span></button>
    </div>
    <div role="tabpanel" className="preview-pane" id={id + '-preview-panel'} aria-labelledby={id + '-preview'} hidden={tab !== 'preview'} tabIndex={0}>
      {tab === 'preview' && <ResultPreview kind={kind} params={params} presets={presets}
        job={previewJob} submitting={submitting} openJob={openJob} create={create} />}
      {tab === 'preview' && recent.length > 0 && <section className="recent-works" aria-label={t('Recent Works')}>
        <div className="recent-heading">
          <h3>{t('Recent Works')}</h3>
          <button className="text-button" onClick={() => {
            changePage(0)
            setTab('works')
            requestAnimationFrame(() => document.getElementById(id + '-works-panel')?.focus())
          }}>{t('View All')}<ArrowRight size={13} /></button>
        </div>
        <div className="recent-items">
          {recent.map(({ job, asset }) => <button key={asset.id} onClick={() => openJob(job)}
            title={job.prompt || asset.name} aria-label={t('View result: ') + (job.prompt || asset.name)}>
            <Thumb asset={asset} />
            {asset.kind === 'video' && <span className="recent-video-icon" aria-hidden="true"><Film size={12} /></span>}
            {asset.kind === 'audio' && <small>{job.prompt || asset.name}</small>}
          </button>)}
        </div>
      </section>}
    </div>
    <div ref={worksPanel} role="tabpanel" id={id + '-works-panel'} aria-labelledby={id + '-works'} hidden={tab !== 'works'} tabIndex={0}>
      {tab === 'works' && (history.isPending || history.isError
        ? <JobPageNotice error={history.error} retry={() => void history.refetch()} />
        : <>
          {works.length ? <div className="result-works">
            {works.map(({ job, asset }) => <Work key={asset.id} job={job} asset={asset} openJob={openJob} />)}
          </div> : <Empty title={t('No creations yet')} detail={t('Your result will appear here once it is ready.')} icon={<Layers size={26} />} />}
          <Pager offset={offset} limit={limit} total={history.data.total} onChange={changePage} />
        </>)}
    </div>
    <div role="tabpanel" className="request-pane" id={id + '-api-panel'} aria-labelledby={id + '-api'} hidden={tab !== 'api'} tabIndex={0}>
      {tab === 'api' && (requestBody ? <RequestDetails body={requestBody} />
        : <Empty title={t('Select a model to see the request.')} />)}
    </div>
  </aside>
}
