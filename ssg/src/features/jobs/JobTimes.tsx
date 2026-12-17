import { useTranslation } from '../../shared/i18n'
import { formatDate } from '../../shared/utils/format'
import type { JobSummary } from './types'

export function JobTimes({ job }: { job: JobSummary }) {
  const { t, locale } = useTranslation()
  return <small className="job-times">
    <span>{t('Submitted at')} <time dateTime={job.created_at}>{formatDate(job.created_at, locale, true)}</time></span>
    {job.ended_at && <span>{t('Ended at')} <time dateTime={job.ended_at}>{formatDate(job.ended_at, locale, true)}</time></span>}
  </small>
}
