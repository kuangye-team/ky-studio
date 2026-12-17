export function formatDate(value: string, locale: string, seconds = false) {
  const time = new Date(value)
  if (Number.isNaN(time.getTime())) return '—'
  return time.toLocaleString(locale, {
    month: 'short',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
    second: seconds ? '2-digit' : undefined,
  })
}

export function formatSize(size: number) {
  if (size < 1024) return size + ' B'
  if (size < 1024 * 1024) return Math.round(size / 1024) + ' KB'
  return (size / (1024 * 1024)).toFixed(1) + ' MB'
}

export function fileName(path: string) {
  return path.slice(path.lastIndexOf('/') + 1)
}

export function modelSize(bytes: number | null) {
  if (bytes === null) return '—'
  return bytes < 1024 ** 3 ? formatSize(bytes) : (bytes / 1024 ** 3).toFixed(1) + ' GB'
}
