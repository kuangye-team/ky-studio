import { Check, Download } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { useTranslation } from '../../shared/i18n'
import type { Asset } from './types'

export function AssetDownload({ asset, work = false }: { asset: Pick<Asset, 'url' | 'name'>; work?: boolean }) {
  const { t } = useTranslation()
  const [requested, setRequested] = useState(false)
  const timer = useRef<number>(undefined)
  useEffect(() => () => window.clearTimeout(timer.current), [])

  function acknowledge() {
    setRequested(true)
    window.clearTimeout(timer.current)
    timer.current = window.setTimeout(() => setRequested(false), 3000)
  }

  const Icon = requested ? Check : Download
  return (
    <a className={work ? 'text-button download-link' : 'text-button'} href={asset.url} download={asset.name}
      onClick={acknowledge} aria-live="polite">
      <Icon size={work ? 15 : 16} aria-hidden="true" />
      {requested ? t('Download requested') : t(work ? 'Download work' : 'Download')}
    </a>
  )
}
