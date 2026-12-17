import { useEffect, useState } from 'react'

export function useVideoSize(url?: string) {
  const [source, setSource] = useState<{ url: string; width: number; height: number; seconds: number }>()
  useEffect(() => {
    if (!url) return
    const video = document.createElement('video')
    video.preload = 'metadata'
    video.onloadedmetadata = () => {
      if (video.videoWidth && video.videoHeight) setSource({
        url, width: video.videoWidth, height: video.videoHeight, seconds: video.duration,
      })
    }
    video.src = url
    return () => { video.onloadedmetadata = null; video.removeAttribute('src'); video.load() }
  }, [url])
  return source?.url === url ? source : undefined
}
