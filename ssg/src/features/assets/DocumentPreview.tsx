import { useEffect, useState } from 'react'
import type { PreviewFile } from './types'
import { useTranslation } from '../../shared/i18n'

type DocumentContent = { text: string; html?: string }

async function readDocument(url: string, mime: string, signal: AbortSignal, preview: boolean): Promise<DocumentContent> {
  const response = await fetch(url, { signal })
  if (!response.ok) throw new Error('Could not open the document.')
  if (mime.startsWith('text/')) {
    const text = (await response.text()).replace(/\r\n?/g, '\n')
    if (mime !== 'text/markdown' || !preview) return { text }
    const { Marked } = await import('marked')
    // Treat embedded HTML and model references such as <image1> as literal text.
    const markdown = new Marked({ breaks: true, renderer: {
      link({ tokens }) { return this.parser.parseInline(tokens) },
      html: ({ text }) => text.replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;'),
    } })
    return { text, html: await markdown.parse(text) }
  }
  const [{ renderAsync }, data] = await Promise.all([import('docx-preview'), response.arrayBuffer()])
  signal.throwIfAborted()
  const container = document.createElement('div')
  await renderAsync(data, container, undefined, {
    inWrapper: false, ignoreWidth: true, ignoreHeight: true, ignoreFonts: true,
    useBase64URL: true, renderAltChunks: false,
  })
  if (preview) {
    container.querySelectorAll('a').forEach(link => link.removeAttribute('href'))
    return { text: '', html: container.innerHTML }
  }
  // Only the main body belongs in a prompt, without page headers and footers.
  container.querySelectorAll('br').forEach(br => br.replaceWith('\n'))
  const text = Array.from(container.querySelectorAll('article p'), p => p.textContent).join('\n')
  return { text }
}

export function useDocument(asset?: PreviewFile, preview = false) {
  const [result, setResult] = useState<{ url: string; content?: DocumentContent }>()
  const url = asset?.url
  const mime = asset?.mime
  useEffect(() => {
    if (!url || !mime) return
    const controller = new AbortController()
    readDocument(url, mime, controller.signal, preview)
      .then(content => { if (!controller.signal.aborted) setResult({ url, content }) })
      .catch(() => { if (!controller.signal.aborted) setResult({ url }) })
    return () => controller.abort()
  }, [url, mime, preview])
  return result?.url === url ? result : undefined
}

// Keep document styles isolated from the workspace and prevent external resource loads.
const frameHead = `<!doctype html>
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data:">
<style>
  body { margin: auto; max-width: 52rem; padding: clamp(16px, 5vw, 44px); color: #262432;
    font: 16px/1.7 system-ui, sans-serif; overflow-wrap: anywhere; }
  section.docx { padding: 0 !important; overflow: auto !important; }
  section + section { margin-top: 2em; }
  h1, h2, h3 { line-height: 1.3; }
  body > :first-child { margin-top: 0; }
  img { max-width: 100%; object-fit: contain; }
  table { border-collapse: collapse; }
  td, th { padding: 6px; border: 1px solid #ddd; }
  pre, blockquote { white-space: pre-wrap; padding: 12px; background: #f4f4f7; margin-inline: 0; }
  a { pointer-events: none; color: inherit; }
</style>`

export default function DocumentPreview({ asset }: { asset: PreviewFile }) {
  const { t } = useTranslation()
  const result = useDocument(asset, true)
  if (!result) return <p className="field-help" role="status">{t('Opening document…')}</p>
  if (!result.content) return <p className="preview-error" role="status">{t('This file cannot be previewed.')}</p>
  const { html, text } = result.content
  return html === undefined ? <pre className="document-text">{text}</pre>
    : <iframe className="document-frame" title={asset.name} sandbox="" srcDoc={frameHead + html} />
}
