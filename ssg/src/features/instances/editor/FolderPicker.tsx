import { useQueries } from '@tanstack/react-query'
import { Check, LoaderCircle, RotateCw, X } from 'lucide-react'
import { useState } from 'react'
import { api, post } from '../../../shared/api/client'
import { useTranslation } from '../../../shared/i18n'
import { DialogAction, Modal } from '../../../shared/ui'
import FolderTree from '../FolderTree'

interface FolderListing {
  path: string
  roots: string[]
  branches: { path: string; directories: string[] }[]
}

export default function FolderPicker({ value, choose, close }: {
  value: string
  choose: (path: string) => void
  close: () => void
}) {
  const { t } = useTranslation()
  const [selected, setSelected] = useState<string>()
  // Keep already opened branches available until the picker closes.
  const [paths, setPaths] = useState([value])
  const listings = useQueries({
    queries: paths.map((path, index) => ({
      queryKey: ['instance-folders', path, index === 0],
      gcTime: 0,
      staleTime: Infinity,
      queryFn: ({ signal }: { signal: AbortSignal }) =>
        api<FolderListing>('/instances/folders', { ...post({ path, ancestors: index === 0 }), signal }),
    })),
  })
  const initial = listings[0].data
  const path = selected ?? initial?.path ?? ''
  const branches = new Map<string, string[]>()
  const loading = new Set<string>()
  listings.forEach((listing, index) => {
    if (listing.isFetching) loading.add(paths[index])
    for (const branch of listing.data?.branches ?? []) branches.set(branch.path, branch.directories)
  })
  function expand(folder: string) {
    const listing = listings[paths.indexOf(folder)]
    if (listing?.isError) void listing.refetch()
    if (!listing) setPaths(previous => [...previous, folder])
  }

  return (
    <Modal title={t('Choose folder')} close={close} wide>
      <div className="modal-body env-folder">
        {listings[0].isPending && (
          <div className="folder-loading" role="status">
            <LoaderCircle size={16} className="spin" />{t('Loading folders…')}
          </div>
        )}
        {initial && (
          <FolderTree
            label={t('Choose folder')}
            roots={initial.roots}
            branches={branches}
            initialExpanded={initial.branches.map(branch => branch.path)}
            value={path}
            onChange={setSelected}
            load={expand}
            loading={loading}
          />
        )}
        {listings.map((listing, index) => listing.isError && (
          <div className="inline-message bad folder-line" role="alert" key={paths[index]}>
            <span>{paths[index]
              ? t('Could not open “{{folder}}”.', { folder: paths[index] })
              : t('Could not load folders.')}</span>
            <DialogAction icon={RotateCw} className="text-button" onClick={() => listing.refetch()}>
              {t('Retry')}
            </DialogAction>
          </div>
        ))}
        <div className="actions end wrap">
          <DialogAction icon={X} className="secondary" onClick={close}>{t('Cancel')}</DialogAction>
          <DialogAction
            icon={Check}
            className="primary"
            disabled={!branches.has(path)}
            onClick={() => choose(path)}
          >
            {t('Use this folder')}
          </DialogAction>
        </div>
      </div>
    </Modal>
  )
}
