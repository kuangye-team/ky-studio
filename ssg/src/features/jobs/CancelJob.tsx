import { CircleStop } from 'lucide-react'
import { useState } from 'react'
import { useCancelJob } from './queries'
import { message } from '../../shared/api/client'
import type { Job } from './types'
import { localizeMessage, useTranslation } from '../../shared/i18n'
import { DialogAction } from '../../shared/ui'

export default function CancelJob({ job }: { job: Job }) {
  const cancelJob = useCancelJob()
  const { t } = useTranslation()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')

  async function cancel() {
    setBusy(true)
    setError('')
    try {
      await cancelJob(job.id)
    } catch (reason) {
      setError(message(reason))
    } finally {
      setBusy(false)
    }
  }

  return <>
    <DialogAction icon={CircleStop} className="text-button" busy={busy} onClick={cancel}>
      {t(busy ? 'Cancelling' : 'Cancel job')}
    </DialogAction>
    {error && <span role="alert" className="result-error">{localizeMessage(error, t)}</span>}
  </>
}
