import type { Job } from './types'

export function isActiveJob(job: Job) {
  return job.status === 'queued' || job.status === 'running' || job.status === 'cancelling'
}

export const jobLabels: Record<Job['status'], string> = {
  queued: 'Queued',
  cancelling: 'Cancelling',
  cancelled: 'Cancelled',
  running: 'Generating',
  completed: 'Completed',
  failed: 'Generation failed',
}
