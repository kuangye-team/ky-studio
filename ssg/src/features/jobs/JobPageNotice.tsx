import { queryError } from '../../shared/api/query'
import { localizeMessage, useTranslation } from '../../shared/i18n'

export function JobPageNotice({ error, retry }: { error: unknown; retry: () => void }) {
  const { t } = useTranslation()
  return error ? (
    <div role="alert" className="inline-message bad">
      {localizeMessage(queryError(error), t)}
      <button className="text-button" onClick={retry}>{t('Retry')}</button>
    </div>
  ) : <div role="status" className="inline-message">{t('Loading tasks…')}</div>
}
