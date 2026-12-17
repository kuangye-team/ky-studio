import type { LicenseInfo } from '../../features/licenses/terms'

export class LicenseReviewRequired extends Error {
  constructor(readonly license: LicenseInfo) {
    super('Review the model license before generating.')
  }
}

export class ModelCompletionRequired extends Error {
  constructor(message: string, readonly fileId: string) {
    super(message)
  }
}

export class ApiError extends Error {
  constructor(message: string, readonly status: number) {
    super(message)
  }
}

export const sessionExpiredEvent = 'studio-session-expired'

export async function api<T>(path: string, init?: RequestInit): Promise<T> {
  let response: Response
  try {
    response = await fetch('/api' + path, init)
  } catch {
    throw new Error('Could not reach the workspace. Check your connection and try again.')
  }
  if (!response.ok) {
    if (response.status === 401 && path !== '/auth/login') {
      window.dispatchEvent(new Event(sessionExpiredEvent))
    }
    const body = await response.json().catch(() => ({}))
    if (body.detail?.code === 'license_review') {
      throw new LicenseReviewRequired(body.detail.license)
    }
    if (body.detail?.code === 'model_completion') {
      throw new ModelCompletionRequired(body.detail.message, body.detail.file_id)
    }
    throw new ApiError(
      typeof body.detail === 'string' ? body.detail : 'The operation is not yet complete, please try again later.',
      response.status,
    )
  }
  if (response.status === 204) return undefined as T
  return response.json()
}

export function post(data: unknown): RequestInit {
  return {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(data),
  }
}

export function message(error: unknown) {
  return error instanceof Error ? error.message : 'Operation not completed, please try again.'
}
