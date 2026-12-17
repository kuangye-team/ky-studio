import { ZoomIn, ZoomOut } from 'lucide-react'
import { useState, type CSSProperties, type ReactNode } from 'react'
import { TransformComponent, TransformWrapper, useControls, useTransformComponent } from 'react-zoom-pan-pinch'
import { useTranslation } from '../../shared/i18n'
import { Preview } from './Preview'
import type { PreviewFile } from './types'

const minScale = 0.25
const maxScale = 8

export function ImageZoom({ children }: { children: ReactNode }) {
  const reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)').matches
  return <TransformWrapper minScale={minScale} maxScale={maxScale} centerOnInit centerZoomedOut disablePadding
    wheel={{ step: 0.0025 }} doubleClick={{ mode: 'toggle', step: 1, animationTime: reducedMotion ? 0 : 180 }}
    keyboard={{ disabled: false, animationTime: reducedMotion ? 0 : 100 }}
    panning={{ allowRightClickPan: false, releaseAtBounds: true, velocityDisabled: reducedMotion }}
    autoAlignment={{ animationTime: 0 }}
    onZoomStart={(_, event) => {
      // A double tap can also synthesize a mouse double click and undo the zoom.
      if (event.type === 'touchstart' && event.cancelable) event.preventDefault()
    }}>
    {children}
  </TransformWrapper>
}

export function ZoomControls() {
  const { t } = useTranslation()
  const { zoomIn, zoomOut, resetTransform } = useControls()
  const scale = useTransformComponent(({ state }) => state.scale)
  const percentage = Math.round(scale * 100) + '%'
  return <>
    <button type="button" className="icon-button" aria-label={t('Zoom out of image')} title={t('Zoom out of image')}
      disabled={scale <= minScale} onClick={() => zoomOut(0.25, 0)}><ZoomOut size={19} /></button>
    <button type="button" className="icon-button zoom-level" aria-label={percentage + ' · ' + t('Reset zoom')}
      title={t('Reset zoom')} onClick={() => resetTransform(0)}>{percentage}</button>
    <button type="button" className="icon-button" aria-label={t('Zoom in on image')} title={t('Zoom in on image')}
      disabled={scale >= maxScale} onClick={() => zoomIn(0.25, 0)}><ZoomIn size={19} /></button>
  </>
}

export function ZoomableImage({ asset, onError }: { asset: PreviewFile; onError: () => void }) {
  const [ratio, setRatio] = useState(1)
  const canPan = useTransformComponent(({ state }) => state.scale > 1)
  return <TransformComponent wrapperClass={canPan ? 'image-zoom can-pan' : 'image-zoom'} contentClass="zoom-content"
    wrapperStyle={{ '--image-ratio': ratio } as CSSProperties}>
    <Preview asset={asset} onError={onError} onDimensions={(width, height) => setRatio(width / height)} />
  </TransformComponent>
}
