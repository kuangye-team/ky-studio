import { queryError } from '../shared/api/query'
import { useInstances, useEngineStatus } from '../features/instances/queries'
import { useAsset, useAssets } from '../features/assets/queries'
import { useJobActivity, useJob } from '../features/jobs/queries'
import { localizeMessage, useTranslation } from '../shared/i18n'
import { useCallback, useEffect, useRef, useState } from 'react'
import { ChevronRight, CircleAlert, CircleCheck, FolderOpen, LoaderCircle, Menu, Monitor, Plus, Search, Settings2, Shapes, X } from 'lucide-react'
import { engineLabels } from '../features/instances/scenes'
import { message } from '../shared/api/client'
import { windowDragRegion } from '../shared/desktop'
import { modes, firstMode, toolCategory } from '../features/creation/modes'
import type { Asset } from '../features/assets/types'
import type { JobSummary } from '../features/jobs/types'
import type { Mode } from '../features/creation/types'
import Create from '../features/creation/Create'
import type { Draft } from '../features/creation/useCreation'
import { Dashboard } from './Dashboard'
import { AssetModal } from '../features/assets/AssetModal'
import { HistoryPage } from '../features/jobs/HistoryPage'
import { JobModal } from '../features/jobs/JobModal'
import { Library } from '../features/assets/Library'
import DeveloperCenter from '../features/developer/DeveloperCenter'
import EnginePage from '../features/instances/EnginePage'
import EnvironmentGuide from '../features/instances/EnvironmentGuide'
import { useWorkflows } from '../features/creation/queries'
import { Empty, Modal, Select } from '../shared/ui'
import BrandWordmark from '../shared/ui/BrandWordmark'
import ThemeSwitcher from '../shared/ui/ThemeSwitcher'
import AccountSettings from '../features/auth/AccountSettings'
import AccountMenu from '../features/auth/AccountMenu'
import type { WorkspaceSession } from '../features/auth/AuthGate'
import SettingsDialog, { type SettingsPage } from '../features/settings/SettingsDialog'
import { UpdateDialog } from '../features/settings/UpdateDialog'
import { UpdateNotice } from '../features/settings/UpdateNotice'
import { useFFmpegSetup } from '../features/settings/ffmpeg'
import { useUpdates } from '../features/settings/updates'
import { getRoute, navigation } from './navigation'
import { Sidebar } from './Sidebar'
import { useWorkspaceEvents } from './events'

export function App({ username, logout, rename, firstRun }: WorkspaceSession) {
  const { t } = useTranslation()
  const [route, setRoute] = useState(getRoute)
  const [guide, setGuide] = useState<'check' | 'add' | null>(firstRun ? 'check' : null)
  const [welcome, setWelcome] = useState('')
  const [sidebar, setSidebar] = useState(false)
  const [openMenus, setOpenMenus] = useState(() => ({
    image: true,
    video: true,
    audio: route.page === 'create' && toolCategory(route.mode) === 'audio',
  }))
  const menuToggle = useRef<HTMLButtonElement>(null)
  const menuClose = useRef<HTMLButtonElement>(null)
  const [accountOpen, setAccountOpen] = useState(false)
  const [settings, setSettings] = useState<SettingsPage | null>(null)
  const setup = useFFmpegSetup()
  const updates = useUpdates()
  const [search, setSearch] = useState(false)
  const [query, setQuery] = useState('')
  const { query: registry, updateInstances, activation } = useInstances()
  const switchingInstance = activation.isPending
  const instances = registry.data ?? null
  const active = instances?.instances.find(i => i.id === instances.active_id)
  const catalog = useWorkflows(route.page === 'create' ? route.mode : undefined)
  const workflows = catalog.workflows
  const activity = useJobActivity()
  const { query: status, refresh: refreshStatus } = useEngineStatus(active, 'active')
  useWorkspaceEvents(instances, route.page === 'engine')
  const engine = status.data ?? null
  const empty = instances?.instances.length === 0
  const skipGuide = route.page !== 'home' || sidebar || search || accountOpen || !!settings ||
    registry.isError || (!!instances && !empty)
  useEffect(() => {
    // Never interrupt a later visit or a user who has already moved on.
    if (guide === 'check' && skipGuide) setGuide(null)
  }, [guide, skipGuide])
  const errors = {
    instances: queryError(registry.error), engine: queryError(status.error),
  }
  const [assetId, setAssetId] = useState('')
  const [jobId, setJobId] = useState('')
  const [notice, setNotice] = useState('')
  const [draft, setDraft] = useState<Draft | undefined>()
  const currentDraft = useRef<Draft>(null)
  const [draftKey, setDraftKey] = useState(0)
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined)
  const main = useRef<HTMLElement>(null)
  // Preserve the current form before the instance-keyed creation page remounts.
  const [draftInstance, setDraftInstance] = useState(active?.id)
  if (draftInstance !== active?.id) {
    setDraftInstance(active?.id)
    if (currentDraft.current) setDraft(currentDraft.current)
  }
  const notify = useCallback((s: string) => {
    clearTimeout(timer.current)
    setNotice(s)
    timer.current = setTimeout(() => setNotice(''), 5000)
  }, [])
  function refresh() {
    void registry.refetch()
    void activity.refetch()
    if (active) void refreshStatus()
  }
  function switchInstance(id: string) {
    if (switchingInstance || id === active?.id) return
    activation.mutate(id, { onError: error => notify(message(error)) })
  }
  useEffect(() => () => clearTimeout(timer.current), [])
  useEffect(() => {
    const hash = () => {
      const next = getRoute()
      setDraft(current => next.page === 'create' && current?.mode === next.mode ? current : undefined)
      setRoute(next)
      if (next.page === 'create') setOpenMenus((old) => ({ ...old, [toolCategory(next.mode)]: true }))
      setSidebar(false)
      setSearch(false)
      setAssetId('')
      setJobId('')
      main.current?.scrollTo({ top: 0 })
    }
    const shortcut = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault()
        if (!document.querySelector('dialog[open]')) {
          setSidebar(false)
          setQuery('')
          setSearch(true)
        }
      }
      if (e.key === 'Escape' && !document.querySelector('dialog[open]')) setSidebar(false)
    }
    window.addEventListener('hashchange', hash)
    window.addEventListener('keydown', shortcut)
    return () => {
      window.removeEventListener('hashchange', hash)
      window.removeEventListener('keydown', shortcut)
    }
  }, [])
  useEffect(() => {
    if (!sidebar) return
    const desktop = window.matchMedia('(min-width: 761px)')
    const closeOnDesktop = () => { if (desktop.matches) setSidebar(false) }
    desktop.addEventListener('change', closeOnDesktop)
    menuClose.current?.focus()
    return () => {
      desktop.removeEventListener('change', closeOnDesktop)
      menuToggle.current?.focus({ preventScroll: true })
    }
  }, [sidebar])
  function navigate(page: string, mode: Mode = 't2i') {
    setSidebar(false)
    setSearch(false)
    setAssetId('')
    setJobId('')
    location.hash = '/' + page + (page === 'create' ? '/' + mode : '')
    if (page === 'create') setOpenMenus((old) => ({ ...old, [toolCategory(mode)]: true }))
    setRoute({ page, mode })
  }
  function create(mode: Mode, initial?: Draft) {
    setDraft(initial)
    setDraftKey((n) => n + 1)
    navigate('create', mode)
  }
  const asset = useAsset(assetId)
  const job = useJob(jobId)
  const selectedAsset = asset.isError ? undefined : asset.data
  const selectedJob = job.isError ? undefined : job.data
  const missing = assetId && !selectedAsset ? asset : jobId && !selectedJob ? job : null
  const closeDetails = () => { setJobId(''); setAssetId('') }
  const engineStatus = errors.engine ? t('Cannot connect') : engine ? t(engineLabels[engine.status]) : t('Connecting')
  const openSearch = () => {
    setQuery('')
    setSearch(true)
  }
  const showAsset = (a: Asset) => setAssetId(a.id)
  const showJob = (j: JobSummary) => setJobId(j.id)
  const q = query.trim().toLowerCase()
  const searchMedia = useAssets({ q, limit: 30 }, search && !!q)
  // Keep the startup indicator until the first instance lookup settles, never during refreshes.
  if (!registry.isFetched) return null

  const matches = [
    ...navigation.map((n) => ({
      name: t(n.label),
      group: t('Workspace'),
      icon: n.icon,
      action: () => n.category ? create(firstMode[n.category]) : navigate(n.id),
    })),
    ...modes.map((m) => ({
      name: t(m.title) + ' ' + m.id.toUpperCase(),
      group: t('Creation Tools'),
      icon: Shapes,
      action: () => create(m.id),
    })),
    ...([
      ['General', 'general'], ['Components', 'components'],
      ['About Skiff', 'about'], ['Check for updates', 'about'],
      ['Licenses & credits', 'licenses'], ['Privacy', 'privacy'],
    ] as const).map(([name, page]) => ({
      name: page === 'components' ? t(name) + ' · FFmpeg' : t(name),
      group: t('Settings'), icon: Settings2, action: () => setSettings(page),
    })),
    ...(searchMedia.data?.items ?? []).map((a) => ({
      name: a.name,
      group: t('Media'),
      icon: FolderOpen,
      action: () => showAsset(a),
    })),
  ]
    .filter((item) => (item.name + item.group).toLowerCase().includes(q))
    .slice(0, q ? 30 : 9)
  return (
    <div className="shell">
      <Sidebar
        route={route} sidebar={sidebar} setSidebar={setSidebar}
        menuClose={menuClose} openMenus={openMenus} setOpenMenus={setOpenMenus}
        resetDraft={() => setDraft(undefined)} openSettings={() => setSettings(setup ? 'components' : 'general')}
        settingsHint={setup ?? (updates.available ? 'available' : 'current')}
      />
      <div className="workspace" inert={sidebar}>
        <header>
          <div className="topbar" data-tauri-drag-region={windowDragRegion}>
            <button
              className="menu-toggle"
              ref={menuToggle}
              aria-expanded={sidebar}
              aria-controls="workspace-menu"
              aria-label={t('Open navigation')}
              onClick={() => setSidebar(true)}
            >
              <Menu size={21} />
            </button>
            <a className="mobile-brand" href="#/home" aria-label={t('Skiff workspace')}><BrandWordmark /></a>
            <button className="quick-search" aria-label={t('Search workspace')} onClick={openSearch}>
              <Search size={16} />
              <span>{t('Search workspace')}</span>
              <kbd>{/Mac|iPhone|iPad/.test(navigator.platform) ? '⌘' : 'Ctrl'} K</kbd>
            </button>
            <div className="top-actions">
              <div className="instance-switcher">
                {empty ? (
                  <button className="select-toggle" aria-label={t('Prepare your creation environment')}
                    onClick={() => setGuide('add')}>
                    {guide === 'check' ? <LoaderCircle className="spin" size={16} /> : <Plus size={16} />}
                    <span className="instance-switcher-name">{t(guide === 'check' ? 'Searching…' : 'Set up environment')}</span>
                  </button>
                ) : <Select
                  label={active ? t('Switch ComfyUI instance, current instance: {{name}}', { name: active.name }) : t('Switch ComfyUI instance')}
                  value={active?.id || ''}
                  options={instances?.instances.map((item) => ({
                    value: item.id,
                    label: item.id==='default'?t(item.name):item.name,
                    group: t('ComfyUI instances'),
                    note: item.kind === 'local' ? t('Local') : t('Remote'),
                  })) || []}
                  trigger={<>
                    <Monitor className="instance-switcher-icon" size={19} aria-hidden="true" />
                    <span className={'engine-state ' + (errors.engine ? 'error' : engine?.status || '')} title={engineStatus}><i /></span>
                    <span className="instance-switcher-name">
                      {switchingInstance ? t('Switching…') : active?.id==='default'? t(active.name):active?.name || t('ComfyUI instances')}
                    </span>
                  </>}
                  disabled={switchingInstance}
                  onChange={(id) => void switchInstance(id)}
                  action={{ label: <><Settings2 size={15} />{t('Manage instances')}</>, onClick: () => navigate('engine') }}
                />}
              </div>
              <ThemeSwitcher />
              <AccountMenu username={username} openAccount={() => setAccountOpen(true)} logout={logout} />
            </div>
          </div>
          <UpdateNotice updates={updates} view={() => setSettings('about')} />
        </header>
        <main className="content-container" ref={main} inert={switchingInstance}>
          <div key={route.page} className={'content-inner' + (route.page === 'create' ? ' creation-workspace' : '')}>
            {route.page === 'home' && (
              <Dashboard create={create} environment={
                (empty && !guide) || (welcome && welcome === active?.id) ? (
                  <div className="environment-notice" role="status">
                    {empty ? <Monitor size={21} /> : engine?.status === 'running' ? <CircleCheck size={21} />
                      : !engine || engine.status === 'starting' ? <LoaderCircle className="spin" size={21} /> : <CircleAlert size={21} />}
                    <span>
                      <strong>{empty ? t('Prepare your creation environment')
                        : engine?.status === 'running' ? t('Ready to create') : engineStatus}</strong>
                      <small>{empty ? t('Connect to ComfyUI when you’re ready to generate.')
                        : [active?.name, engine?.device === 'mps' ? 'Apple GPU' : engine?.device].filter(Boolean).join(' · ')}</small>
                    </span>
                    <button className="text-button" onClick={() => empty ? setGuide('add') : navigate('engine')}>
                      {t(empty ? 'Set up now' : 'Manage instances')}<ChevronRight size={15} />
                    </button>
                    {!empty && <button className="icon-button" aria-label={t('Dismiss message')} onClick={() => setWelcome('')}><X size={16} /></button>}
                  </div>
                ) : null
              } />
            )}
            {route.page === 'create' && (
              <Create
                key={JSON.stringify([route.mode, draftKey, active?.id])}
                mode={route.mode}
                instance={active}
                engine={errors.engine ? null : engine}
                draftSnapshot={currentDraft}
                draft={draft?.mode === route.mode ? draft : undefined}
                create={(d) => create(d.mode, d)}
                workflows={workflows}
                openJob={showJob}
                setupEnvironment={() => setGuide('add')}
                openComponents={() => setSettings('components')}
                notify={notify}
                openJobs={() => navigate('jobs')}
                apiError={catalog.error || errors.instances}
                ready={catalog.ready}
                retry={() => {
                  catalog.reload()
                  void refresh()
                }}
              />
            )}
            {route.page === 'developer' && <DeveloperCenter />}
            {route.page === 'library' && (
              <Library select={showAsset} notify={notify} />
            )}
            {route.page === 'jobs' && (
              <HistoryPage openJob={showJob} create={() => create('t2i')} />
            )}
            {route.page === 'engine' && (
              <EnginePage
                instances={instances}
                updateInstances={updateInstances}
                activate={activation.mutateAsync}
                refreshError={errors.instances || errors.engine}
              />
            )}
          </div>
        </main>
      </div>
      {guide && instances && (guide === 'add' || !skipGuide) && (
        <EnvironmentGuide
          list={instances}
          initial={guide === 'check'}
          close={() => setGuide(null)}
          added={(saved, manage, failure) => {
            if (manage) navigate('engine')
            else setWelcome(saved.id)
            if (failure) notify(failure)
          }}
        />
      )}
      {settings && <SettingsDialog initialPage={settings} close={() => setSettings(null)}
        updates={updates} busy={activity.data?.active ?? false} />}
      <UpdateDialog updates={updates} busy={activity.data?.active ?? false} />
      {accountOpen && <AccountSettings username={username} close={() => setAccountOpen(false)} saved={name => {
        rename(name)
        setAccountOpen(false)
        notify('Account updated.')
      }} />}
      {search && (
        <Modal title={t('Search workspace')} close={() => setSearch(false)}>
          <div className="command-input">
            <Search size={20} />
            <input
              autoFocus
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder={t('Search tools or media')}
              aria-label={t('Search tools or media')}
            />
          </div>
          <div className="command-list">
            {matches.length ? (
              matches.map((m, i) => (
                <button
                  key={m.group + i}
                  onClick={() => {
                    setSearch(false)
                    m.action()
                  }}
                >
                  <m.icon size={17} />
                  <span>{m.name}</span>
                  <small>{m.group}</small>
                  <ChevronRight size={14} />
                </button>
              ))
            ) : q && searchMedia.isPending ? <p role="status">{t('Loading media…')}</p>
              : searchMedia.error ? <p role="alert">{localizeMessage(message(searchMedia.error), t)}</p> : (
              <Empty title={t('No matches')} detail={t('Try a different search term.')} />
            )}
          </div>
        </Modal>
      )}
      {missing && <Modal title={jobId ? t('Job details') : t('Media')} close={closeDetails}>
        <div className="modal-body">
          {missing.isPending ? <p role="status">{t(jobId ? 'Loading tasks…' : 'Loading media…')}</p> :
            <div role="alert" className="inline-message bad">
              <CircleAlert size={16} />
              {missing.error ? localizeMessage(message(missing.error), t) : t('Media details are unavailable')}
              <button className="text-button" onClick={() => void missing.refetch()}>{t('Retry')}</button>
            </div>}
        </div>
      </Modal>}
      {selectedAsset && (
        <AssetModal
          key={selectedAsset.id}
          asset={selectedAsset}
          close={() => setAssetId('')}
          removed={() => notify('Media file deleted.')}
          create={(d) => create(d.mode, d)}
        />
      )}
      {selectedJob && (
        <JobModal
          key={selectedJob.id}
          removed={() => {
            setJobId('')
            notify('Job deleted.')
          }}
          job={selectedJob}
          instanceName={instances?.instances.find((i) => i.id === selectedJob.instance_id)?.name}
          close={() => setJobId('')}
          create={(d) => create(d.mode, d)}
        />
      )}
      {notice && (
        <div className="toast" role="status">
          <span>{localizeMessage(notice, t)}</span>
          <button aria-label={t('Dismiss message')} onClick={() => setNotice('')}>
            <X size={14} />
          </button>
        </div>
      )}
    </div>
  )
}
