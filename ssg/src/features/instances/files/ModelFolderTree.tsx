import { useQueries } from '@tanstack/react-query'
import { useState } from 'react'
import { api } from '../../../shared/api/client'
import { useTranslation } from '../../../shared/i18n'
import FolderTree from '../FolderTree'
import type { FileListing } from './types'
import './model-upload.css'

function ancestors(path: string) {
  const parents = ['']
  const parts = path.split('/')
  for (let i = 1; i < parts.length; i++) parents.push(parts.slice(0, i).join('/'))
  return parents
}

// Read only the opened branches, independent of the file browser's current page.
async function branch(url: string, revision: string, folder: string, signal: AbortSignal) {
  const children: string[] = []
  const writable = new Set<string>()
  let offset: number | null = 0
  while (offset !== null) {
    const params = new URLSearchParams({ folder, folders_only: 'true', offset: String(offset) })
    const page: FileListing = await api(url + '?' + params, { signal, headers: { 'If-Match': revision } })
    for (const item of page.items) if (item.directory) children.push(item.path)
    for (const path of page.destinations) writable.add(path)
    offset = page.next_offset
  }
  return { children, writable }
}

export default function ModelFolderTree({ url, revision, models, value, onChange }: {
  url: string
  revision: string
  models: boolean
  value: string
  onChange: (path: string) => void
}) {
  const { t } = useTranslation()
  const [initial] = useState(() => ancestors(value))
  const [paths, setPaths] = useState(initial)
  const listings = useQueries({
    queries: paths.map(folder => ({
      queryKey: ['upload-folders', url, revision, folder],
      queryFn: ({ signal }: { signal: AbortSignal }) => branch(url, revision, folder, signal),
      gcTime: 0,
      staleTime: Infinity,
    })),
  })
  const display = (path: string) => models ? path : path ? 'input/' + path : 'input'
  const relative = (path: string) => models ? path : path.slice('input/'.length)
  const branches = new Map<string, string[]>()
  const writable = new Set<string>()
  const loading = new Set<string>()
  listings.forEach((listing, i) => {
    const parent = display(paths[i])
    if (listing.isFetching) loading.add(parent)
    if (!listing.data) return
    branches.set(parent, listing.data.children.map(display))
    for (const path of listing.data.writable) writable.add(display(path))
  })
  function expand(folder: string) {
    const path = relative(folder)
    const listing = listings[paths.indexOf(path)]
    if (listing?.isError) void listing.refetch()
    if (!listing) setPaths(old => [...old, path])
  }

  return (
    <div className="field model-upload-destination">
      <span className="field-label">{t('Save to folder')}</span>
      {listings[0].isPending && <p role="status">{t('Loading folders…')}</p>}
      {listings[0].data && <FolderTree
        label={t('Save to folder')}
        roots={models ? branches.get('') ?? [] : ['input']}
        branches={branches}
        writable={writable}
        initialExpanded={initial.map(display)}
        value={display(value)}
        onChange={path => onChange(relative(path))}
        load={expand}
        loading={loading}
      />}
      {listings.map((listing, i) => listing.isError && (
        <div className="inline-message bad" key={paths[i]} role="alert">
          {paths[i] ? t('Could not open “{{folder}}”.', { folder: paths[i] }) : t('Could not load folders.')}
          <button type="button" className="text-button" onClick={() => void listing.refetch()}>{t('Retry')}</button>
        </div>
      ))}
    </div>
  )
}
