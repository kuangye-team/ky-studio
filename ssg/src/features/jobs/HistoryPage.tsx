import { useEffect, useRef, useState } from 'react'
import { useTranslation } from '../../shared/i18n'
import { usePreference, usePreferenceKey } from '../../shared/preferences'
import { ArrowRight, FileImage, Film, History, Music2, Search } from 'lucide-react'
import { jobLabels } from './status'
import { toolCategories, allModes } from '../creation/modes'
import type { JobSummary } from './types'
import { Thumb } from '../assets/Preview'
import { Empty, Select } from '../../shared/ui'
import { Pager } from '../../shared/ui/Pager'
import { JobTimes } from './JobTimes'
import { JobPageNotice } from './JobPageNotice'
import { useJobs } from './queries'
import './history.css'

const limit = 30

export function HistoryPage({
  openJob,
  create,
}: {
  openJob: (j: JobSummary) => void
  create: () => void
}) {
  const { t } = useTranslation()
  const [status, setStatus] = usePreference(usePreferenceKey('jobs', 'status'), 'all')
  const [category, setCategory] = usePreference(usePreferenceKey('jobs', 'category'), 'all')
  const [text, setText] = useState('')
  const [q, setQuery] = useState('')
  const [offset, setOffset] = useState(0)
  const page = useRef<HTMLDivElement>(null)
  function changePage(next: number) {
    setOffset(next)
    page.current?.closest('main')?.scrollTo({ top: 0 })
  }
  useEffect(() => {
    if (q === text.trim()) return
    const timer = setTimeout(() => {
      setQuery(text.trim())
      setOffset(0)
    }, 250)
    return () => clearTimeout(timer)
  }, [text, q])
  const history = useJobs({ q, status, category, offset, limit })
  const filtered = !!q || status !== 'all' || category !== 'all'
  return (
    <div ref={page} className="page">
      <div className="job-filter">
        <div className="filter-tabs" role="group" aria-label={t('Task category')}>
          {[{ id: 'all', label: 'All' }, ...toolCategories].map(({ id, label }) => (
            <button key={id} aria-pressed={category === id} className={category === id ? 'active' : ''}
              onClick={() => { setCategory(id); setOffset(0) }}>
              {t(label)}
            </button>
          ))}
        </div>
        <div className="tool-filters">
          <label className="search-field">
            <Search size={16} />
            <input type="search" value={text} onChange={e => setText(e.target.value)} maxLength={256}
              aria-label={t('Search tasks')} placeholder={t('Search tasks')} />
          </label>
          <Select
            label={t('Task status')}
            value={status}
            onChange={value => { setStatus(value); setOffset(0) }}
            options={[
              { value: 'all', label: t('All statuses') },
              ...Object.entries(jobLabels).map(([value, label]) => ({ value, label: t(label) })),
            ]}
          />
        </div>
      </div>
      <section className="job-list" aria-busy={history.isFetching}>
        {history.isError || history.isPending ? (
          <JobPageNotice error={history.error} retry={() => void history.refetch()} />
        ) : history.data.items.length ? (
          history.data.items.map((job) => {
            const mode = allModes.find((item) => item.id === job.mode)
            const Icon = mode?.kind === 'audio' ? Music2 : mode?.kind === 'video' ? Film : FileImage
            return <button className="job-row" key={job.id} onClick={() => openJob(job)}>
              <div className="job-thumb">
                {job.outputs[0] ? <Thumb asset={job.outputs[0]} /> : <Icon size={20} />}
              </div>
              <div className="job-main">
                <strong>{job.prompt || t(mode?.title || '')}</strong>
                <small>{t(mode?.title || '')}</small>
                <JobTimes job={job} />
              </div>
              <span className={'status ' + job.status}>{t(jobLabels[job.status])}</span>
              <ArrowRight size={16} />
            </button>
          })
        ) : (
          <Empty
            title={filtered ? t('No matching tasks') : t('No creation tasks yet')}
            detail={q ? t('Try a different search term.') : filtered ? t('Try another category or status.') : t('After submission, you can view progress and works here.')}
            icon={<History size={28} />}
            action={
              !filtered && (
                <button className="secondary" onClick={create}>
                  {t('Start creating')}
                  <ArrowRight size={15} />
                </button>
              )
            }
          />
        )}
      </section>
      {history.data && <Pager offset={offset} limit={limit} total={history.data.total} onChange={changePage} />}
    </div>
  )
}
