import * as Tabs from '@radix-ui/react-tabs'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Check, ChevronRight, Download, FolderOpen, Laptop, LayoutGrid, Link2, LoaderCircle, Play, RefreshCw, Settings2 } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { api, message, post } from '../../shared/api/client'
import { commit, resource } from '../../shared/api/query'
import { localizeMessage, useTranslation } from '../../shared/i18n'
import { DialogAction, Empty, Modal } from '../../shared/ui'
import InstanceEditor, { type Step } from './editor/InstanceEditor'
import { environmentName, recommendations, type Candidate, type Discovery, type LocalDiscovery } from './editor/settings'
import { engineKey, registry, setupKey } from './keys'
import type { Engine, Instance, InstanceList, Progress } from './types'

const methods = [
  ['install', Download, 'Install ComfyUI', 'Prepare the software and plugins for me.'],
  ['existing', FolderOpen, 'Choose a folder', 'Choose an installation folder or a portable package.'],
  ['link', Link2, 'Connect by address', 'Connect to another computer or a cloud server.'],
] as const

interface Props {
  list: InstanceList
  initial?: boolean
  close: () => void
  added: (instance: Instance, manage: boolean, error: string) => void
}

export default function EnvironmentGuide({ list, initial, close, added }: Props) {
  const { t } = useTranslation()
  const client = useQueryClient()
  const [tab, setTab] = useState<string>()
  const [editor, setEditor] = useState<{ step: Step; directory?: string }>()
  const [key, setKey] = useState('')
  const [pending, setPending] = useState<'auto' | 'adopt'>()
  const busy = !!pending
  const [error, setError] = useState('')
  const attempted = useRef(false)
  const first = list.instances.length === 0
  const quick = useQuery({
    ...resource<LocalDiscovery>(['discovery', 'quick'], '/instances/discover?quick=true'),
    gcTime: 0,
  })
  const { options, automatic } = recommendations(quick.data, list.instances)
  const incomplete = quick.isError || quick.data?.incomplete
  const activeTab = tab ?? (quick.isPending || incomplete || options.length ? 'local' : 'other')
  const local = activeTab === 'local'
  const selected = options.find(item => (item.url || item.directory) === key) || options[0]
  const full = useQuery({
    ...resource<Discovery>(['discovery', 'editor'], '/instances/discover'),
    enabled: !!editor && editor.step !== 'link', gcTime: 0,
  })
  const loading = (local && quick.isFetching) || (!!editor && full.isFetching)
  const auto = initial && automatic && local && !editor && !error && !attempted.current

  async function finish(saved: Instance, action: 'install' | 'start' | 'connect') {
    commit<InstanceList>(client, registry, current => {
      const next = current ?? list
      return next.instances.some(item => item.id === saved.id) ? next : {
        active_id: next.active_id || saved.id, instances: [...next.instances, saved],
      }
    })
    // A failed launch still leaves an editable environment. Never issue a second create.
    let failure = ''
    try {
      if (action === 'install') {
        const progress = await api<Progress>('/instances/' + saved.id + '/setup/install', { method: 'POST' })
        commit(client, setupKey(saved), progress)
      } else if (action === 'start') {
        const status = await api<Engine>('/engine/start?instance_id=' + saved.id, { method: 'POST' })
        commit(client, engineKey(saved), status)
      }
    } catch (reason) {
      failure = message(reason)
    }
    added(saved, action === 'install' || !!failure, failure)
    close()
  }

  function name(item: Candidate) {
    const label = environmentName(item) || t('Local ComfyUI')
    return item.url && (options.filter(option => option.url).length > 1 || !first) ? label + ' · ' + new URL(item.url).port : label
  }

  async function adopt(item: Candidate, automatic: boolean) {
    setPending(automatic ? 'auto' : 'adopt')
    setError('')
    try {
      const saved = await api<Instance>('/instances/discovered', post({
        name: name(item), automatic, url: item.url, directory: item.directory,
      }))
      await finish(saved, item.url || !first ? 'connect' : 'start')
    } catch (reason) {
      setError(message(reason))
      void client.invalidateQueries({ queryKey: registry })
    } finally {
      setPending(undefined)
    }
  }

  useEffect(() => {
    if (!auto || loading || attempted.current) return
    attempted.current = true
    void adopt(selected, true)
  }, [auto, loading, selected])

  if (initial && (quick.isPending || auto || pending === 'auto')) return null
  if (editor && (editor.step === 'link' || full.data)) {
    return <InstanceEditor
      add={{ ...editor, discovery: full.data, local: quick.data, first, back: () => setEditor(undefined) }}
      save={async (config, install) => {
        const saved = await api<Instance>('/instances', post(config))
        await finish(saved, install ? 'install' : first && editor.step === 'existing' ? 'start' : 'connect')
      }}
      close={close}
    />
  }
  const title = first ? 'Choose a creation environment' : 'Add a creation environment'
  const action = !first ? 'Add Instance' : selected?.url ? 'Use this environment' : 'Start and use'
  const searching = <p className="env-note" role="status"><LoaderCircle className="spin" size={18} />{t('Looking for local installations…')}</p>
  const feedback = (error || (editor && full.isError)) && <p className="inline-message bad" role="alert">
    {localizeMessage(error || message(full.error), t)}
  </p>
  return (
    <Modal title={t(title)} className="env-wizard env-guide" close={() => { if (!busy) close() }}>
      <Tabs.Root className="guide-tabs" value={activeTab} onValueChange={value => {
        setTab(value)
        setEditor(undefined)
        setError('')
      }}>
        <Tabs.List className="filter-tabs" aria-label={t(title)}>
          <Tabs.Trigger value="local" disabled={busy}><Laptop size={16} />{t('Quick start')}</Tabs.Trigger>
          <Tabs.Trigger value="other" disabled={busy}><LayoutGrid size={16} />{t('Other options')}</Tabs.Trigger>
        </Tabs.List>
        <Tabs.Content value="local" className="guide-scroll" forceMount inert={!local}>
          {!loading && incomplete && <p className="guide-warning" role="alert">{t('We couldn’t finish searching. Try again or add an environment manually.')}</p>}
          {local && loading ? searching : selected ? <>
            <p className="guide-lead">{t(options.length > 1
              ? 'Choose which ComfyUI to use. You can add the others later.'
              : selected.url ? 'ComfyUI is already running. Connecting keeps its current settings.'
              : 'ComfyUI is already installed. You can use it without installing it again.')}</p>
            <div className="guide-list">
              {options.map(item => (
                <button type="button" key={item.url || item.directory} className="env-card" disabled={busy}
                  aria-pressed={selected === item} onClick={() => setKey(item.url || item.directory || '')}>
                  <span className="env-symbol"><Laptop size={21} /></span>
                  <span>
                    <strong>{name(item)}</strong>
                    <small className={item.url ? 'guide-live' : ''}>{item.url
                      ? [t('Running'), item.device === 'mps' ? 'Apple GPU' : item.device?.replace(/^NVIDIA GeForce /, ''), item.vram_total ? Math.round(item.vram_total / 1024 ** 3) + '\u00a0GB' : ''].filter(Boolean).join(' · ')
                      : t('Installed')}</small>
                    <small dir="auto">{item.directory || item.url}</small>
                  </span>
                  {item === selected && <Check size={18} />}
                </button>
              ))}
            </div>
            {first && !selected.url && <button className="text-button" disabled={busy}
              onClick={() => setEditor({ step: 'existing', directory: selected.directory })}>
              <Settings2 size={16} />{t('Startup settings')}
            </button>}
          </> : !incomplete && <Empty title={t('No new ComfyUI installations found on this computer.')}
            detail={t('Open Other options to choose a folder or install ComfyUI.')} />}
          {local && !loading && feedback}
        </Tabs.Content>
        <Tabs.Content value="other" className="guide-scroll" forceMount inert={local}>
          {!local && loading ? searching : <>
            <p className="guide-lead">{t(first
              ? 'Skiff uses ComfyUI to create images, video and audio. Choose how to get started.'
              : 'Choose how to add another environment.')}</p>
            <div className="guide-list">
              {methods.map(([step, Icon, label, detail]) => (
                <button type="button" key={step} className="guide-method" onClick={() => {
                  setError('')
                  setEditor({ step })
                  if (step !== 'link' && full.isError) void full.refetch()
                }}>
                  <span className="env-symbol"><Icon size={21} /></span>
                  <span><strong>{t(label)}</strong><small>{t(detail)}</small></span>
                  <ChevronRight size={17} />
                </button>
              ))}
            </div>
            {!local && feedback}
          </>}
        </Tabs.Content>
      </Tabs.Root>
      <div className="guide-footer">
        {local && <button className="text-button" disabled={busy || loading}
          onClick={() => {
            attempted.current = true
            setTab('local')
            setEditor(undefined)
            setKey('')
            setError('')
            void quick.refetch()
          }}>
          <RefreshCw size={15} />{t('Search again')}
        </button>}
        <div className="actions end">
          <button className="secondary" disabled={busy} onClick={close}>{t(first ? 'Maybe later' : 'Cancel')}</button>
          {local && selected && !loading && <DialogAction icon={first && !selected.url ? Play : Check} className="primary"
            disabled={busy || (!selected.url && !!incomplete)} busy={busy} onClick={() => void adopt(selected, false)}>
            {t(action)}
          </DialogAction>}
        </div>
      </div>
    </Modal>
  )
}
