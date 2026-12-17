import { useQueryClient } from '@tanstack/react-query'
import { useEngineStatus } from './queries'
import { engineKey, instanceKey, registry } from './keys'
import { queryError } from '../../shared/api/query'
import { localizeMessage, useTranslation } from '../../shared/i18n'
import { usePreference, usePreferenceKey } from '../../shared/preferences'
import { useEffect, useState } from 'react'
import {
  Check,
  FolderOpen,
  Info,
  FolderInput,
  FolderOutput,
  KeyRound,
  Laptop,
  Pencil,
  Play,
  Plus,
  Puzzle,
  RefreshCw,
  RotateCw,
  Server,
  Square,
  Trash2,
  X,
} from 'lucide-react'
import { api, message, post } from '../../shared/api/client'
import { engineLabels, remoteSceneLabel } from './scenes'
import type { Engine, Instance, InstanceConfig, InstanceList } from './types'
import InstanceEditor from './editor/InstanceEditor'
import EnvironmentGuide from './EnvironmentGuide'
import InstanceDetails from './InstanceDetails'
import InstanceFiles from './files/InstanceFiles'
import InstancePlugins from './plugins/InstancePlugins'
import InstanceTokens from './InstanceTokens'
import { DialogAction, Modal } from '../../shared/ui'
import InstanceCards from './InstanceCards'
import { InstanceMaintenance } from './InstanceMaintenance'
import './environments.css'

const sections = [
  { id: 'details', label: 'Instance Details', icon: Info },
  { id: 'models', label: 'Model management', icon: FolderOpen },
  { id: 'input', label: 'Input files', icon: FolderInput },
  { id: 'output', label: 'Output files', icon: FolderOutput },
  { id: 'plugins', label: 'Instance plugins', icon: Puzzle },
] as const

interface Props {
  instances: InstanceList | null
  updateInstances: (next: InstanceList) => void
  activate: (id: string) => Promise<InstanceList>
  refreshError: string
}

export default function EnginePage({ instances, updateInstances, activate, refreshError }: Props) {
  const { t } = useTranslation()
  const [selectedId, setSelectedId] = usePreference(usePreferenceKey('engine', 'instance'), '')
  const [section, setSection] = usePreference<(typeof sections)[number]['id']>(
    usePreferenceKey('engine', 'section'),
    'details',
  )
  const [editing, setEditing] = useState<'new' | Instance | null>(null)
  const [tokenInstance, setTokenInstance] = useState<Instance | null>(null)
  const [confirm, setConfirm] = useState<{ action: 'stop' | 'restart' | 'remove'; target: Instance } | null>(
    null,
  )
  const client = useQueryClient()
  const [busy, setBusy] = useState('')
  const [restartCount, setRestartCount] = useState(0)
  const [error, setError] = useState('')
  const [setupError, setSetupError] = useState('')
  const selected =
    instances?.instances.find((i) => i.id === selectedId) ||
    instances?.instances.find((i) => i.id === instances.active_id)
  const active = !!selected && selected.id === instances?.active_id
  // The app and cards already watch the current and other instances respectively.
  const { query: probe, refresh: refreshStatus, update: updateStatus } = useEngineStatus(selected, false)
  const state = probe.data ?? null
  const checking = probe.isFetching || (probe.data === null && !probe.isError)
  const probeError = queryError(probe.error)
  const selectedRevision = JSON.stringify(instanceKey(selected))
  useEffect(() => setError(''), [selectedRevision])

  function refresh() {
    void refreshStatus()
    void client.invalidateQueries({ queryKey: ['details', selected?.id] })
  }
  function focus(saved: Instance, failure = '') {
    setSelectedId(saved.id)
    setSection('details')
    setSetupError(failure)
  }

  async function edit(config: InstanceConfig, id: string) {
    const saved = await api<Instance>('/instances/' + id, { ...post(config), method: 'PUT' })
    const current = client.getQueryData<InstanceList>(registry) ?? instances
    if (current) updateInstances({
      ...current, instances: current.instances.map(item => item.id === id ? saved : item),
    })
    focus(saved)
    void client.invalidateQueries({ queryKey: engineKey(saved), exact: true })
  }

  async function action(name: 'activate' | 'start' | 'stop' | 'restart' | 'remove', target = selected) {
    if (!target || busy) return
    setBusy(name)
    setConfirm(null)
    setError('')
    try {
      if (name === 'activate') {
        await activate(target.id)
      } else if (name === 'remove') {
        await api('/instances/' + target.id, { method: 'DELETE' })
        const current = client.getQueryData<InstanceList>(registry) ?? instances
        if (current)
          updateInstances({
            ...current,
            instances: current.instances.filter((i) => i.id !== target.id),
          })
        setSelectedId('')
      } else {
        const next = await api<Engine>('/engine/' + name + '?instance_id=' + encodeURIComponent(target.id), {
          method: 'POST',
        })
        if (name === 'restart') setRestartCount((count) => count + 1)
        updateStatus(next)
        void client.invalidateQueries({ queryKey: ['details', target.id] })
      }
    } catch (e) {
      setError(message(e))
    } finally {
      setBusy('')
    }
  }
  const scene = state?.scene ?? selected?.scene
  const addInstance = (
    <button className="primary" disabled={!!busy} onClick={() => setEditing('new')}>
      <Plus size={16} />
      {t('Add Instance')}
    </button>
  )
  return (
    <div className="page">
      {!instances && (
        <p className="inline-message" role="status">
          {refreshError || t('Loading instances…')}
        </p>
      )}
      {instances && !selected && (
        <div className="env-intro">
          <Laptop size={30} />
          <h2>{t('Set up your first creation environment')}</h2>
          <p>{t('Install ComfyUI, use an existing installation, or connect to a running service.')}</p>
          {addInstance}
        </div>
      )}
      {instances && selected && (
        <div className="instance-detail">
          <div className="env-toolbar">
            <h2>{t('Creation environments')}</h2>
            {addInstance}
          </div>
          <InstanceCards list={instances} selected={selected.id} select={setSelectedId} />
          <section className="engine-panel instance-overview" aria-label={t('Instance Overview')}>
            <div className="engine-summary">
              <div className="engine-identity">
                <span className="engine-big-icon" aria-hidden="true">
                  {selected.kind === 'local' ? <Laptop size={25} /> : <Server size={25} />}
                </span>
                <div className="instance-heading">
                  <div className="instance-heading-line">
                    <h2>{selected.id === 'default' ? t(selected.name) : selected.name}</h2>
                    {active && (
                      <span className="current-instance">
                        <Check size={13} />
                        {t('Currently Using')}
                      </span>
                    )}
                  </div>
                  <div className="instance-status-line">
                    <span
                      className={'engine-state ' + (state?.status || 'unknown')}
                      title={state?.message && localizeMessage(state.message, t)}
                    >
                      <i />
                      {state
                        ? t(engineLabels[state.status])
                        : checking
                          ? t('Connecting')
                          : t('Unknown Status')}
                    </span>
                    <button
                      className="instance-refresh"
                      disabled={checking || !!busy}
                      aria-label={t('Refresh Connection Status')}
                      title={t('Refresh Connection Status')}
                      onClick={refresh}
                    >
                      <RefreshCw size={13} className={checking ? 'spin' : ''} />
                    </button>
                  </div>
                </div>
              </div>
              <div className="actions wrap instance-actions">
                {!active && (
                  <button className="primary" disabled={!!busy} onClick={() => void action('activate')}>
                    {t('Set as Current Instance')}
                  </button>
                )}
                <button className="secondary" disabled={!!busy} onClick={() => setEditing(selected)}>
                  <Pencil size={14} />
                  {t('Edit Instance')}
                </button>
                <button className="secondary" disabled={!!busy} onClick={() => setTokenInstance(selected)}>
                  <KeyRound size={14} />
                  {t('Download Token')}
                </button>
                <button
                  className="secondary"
                  disabled={!!busy || !state?.can_restart}
                  title={
                    state?.status === 'running' && selected.kind === 'remote' && !state.can_restart
                      ? t('Enable ComfyUI-Manager to restart this remote instance.')
                      : undefined
                  }
                  onClick={() => setConfirm({ action: 'restart', target: selected })}
                >
                  <RotateCw size={14} className={busy === 'restart' ? 'spin' : ''} />
                  {busy === 'restart' ? t('Restarting…') : t('Restart instance')}
                </button>
                {selected.kind === 'local' && (state?.can_start || state?.can_stop) &&
                  (state.can_stop ? (
                    <button
                      className="secondary"
                      disabled={!!busy}
                      onClick={() => setConfirm({ action: 'stop', target: selected })}
                    >
                      <Square size={14} />
                      {t('Stop Service')}
                    </button>
                  ) : (
                    <button className="secondary" disabled={!!busy} onClick={() => void action('start')}>
                      <Play size={14} />
                      {t('Start Service')}
                    </button>
                  ))}
                {!active && (
                  <button
                    className="small-button danger"
                    disabled={!!busy}
                    onClick={() => setConfirm({ action: 'remove', target: selected })}
                  >
                    <Trash2 size={14} />
                    {t('Remove')}
                  </button>
                )}
              </div>
            </div>
            {(probeError || state?.status !== 'running') && (
              <p className="engine-message">
                {localizeMessage(
                  probeError ||
                    state?.message ||
                    (checking ? t('Checking instance connection...') : refreshError) ||
                    '',
                  t,
                )}
              </p>
            )}
            <div className="detail-grid">
              <div>
                <small>{t('Connection Method')}</small>
                <strong>
                  {selected.kind === 'local'
                    ? t('Local')
                    : selected.ssh
                      ? t('Remote · SSH Jumpbox')
                      : t('Remote Direct Connect')}
                </strong>
              </div>
              <div>
                <small>{t('Instance type')}</small>
                <strong>
                  {t(
                    selected.kind === 'remote'
                      ? remoteSceneLabel(scene ?? selected.scene)
                      : 'Standard instance',
                  )}
                </strong>
              </div>
              <div>
                <small>{t('Service Address')}</small>
                <strong>{selected.url}</strong>
              </div>
              {selected.ssh && (
                <div>
                  <small>{t('SSH Jumpbox')}</small>
                  <strong>
                    {selected.ssh.username}@{selected.ssh.host} · {selected.ssh.port}
                  </strong>
                </div>
              )}
              {state?.device && (
                <div>
                  <small>{t('Compute Device')}</small>
                  <strong>{state.device}</strong>
                </div>
              )}
            </div>
            {selected.kind === 'remote' && scene !== 'standard' && (
              <p className="field-help">
                {t('To stop compute charges, shut down the cloud computer in AutoDL.')}
              </p>
            )}
            <InstanceMaintenance
              active={active}
              key={selectedRevision}
              instance={selected}
              engine={state}
              refresh={refresh}
            />
            {(error || setupError) && (
              <p className="inline-message bad" role="alert">
                {localizeMessage(error || setupError, t)}
              </p>
            )}
          </section>
          <div className="filter-tabs instance-sections" role="tablist" aria-label={t('Instance Management')}>
            {sections.map(({ id, label, icon: Icon }, index) => (
              <button
                key={id}
                id={'instance-tab-' + id}
                role="tab"
                className={section === id ? 'active' : ''}
                aria-selected={section === id}
                aria-controls={'instance-panel-' + id}
                tabIndex={section === id ? 0 : -1}
                onClick={() => setSection(id)}
                onKeyDown={(e) => {
                  const target: Record<string, number> = {
                    ArrowRight: (index + 1) % sections.length,
                    ArrowLeft: (index + sections.length - 1) % sections.length,
                    Home: 0,
                    End: sections.length - 1,
                  }
                  if (!Object.hasOwn(target, e.key)) return
                  e.preventDefault()
                  const nextId = sections[target[e.key]].id
                  setSection(nextId)
                  document.getElementById('instance-tab-' + nextId)?.focus()
                }}
              >
                <Icon size={15} />
                {t(label)}
              </button>
            ))}
          </div>
          {sections.map(({ id, label }) => (
            <div
              key={id}
              id={'instance-panel-' + id}
              role="tabpanel"
              aria-labelledby={'instance-tab-' + id}
              hidden={section !== id}
              tabIndex={0}
            >
              {section === id && id === 'details' && (
                <InstanceDetails key={selectedRevision} instance={selected} />
              )}
              {section === id && (id === 'models' || id === 'input' || id === 'output') && (
                <InstanceFiles
                  area={id}
                  label={label}
                  key={selectedRevision}
                  instanceId={selected.id}
                  onOpenPlugins={() => setSection('plugins')}
                />
              )}
              {id === 'plugins' && (
                <InstancePlugins
                  key={selectedRevision + restartCount}
                  instanceId={selected.id}
                  status={state?.status}
                  visible={section === id}
                />
              )}
            </div>
          ))}
        </div>
      )}
      {editing === 'new' && instances && (
        <EnvironmentGuide list={instances} close={() => setEditing(null)}
          added={(saved, _, failure) => focus(saved, failure)} />
      )}
      {editing && editing !== 'new' && (
        <InstanceEditor instance={editing} close={() => setEditing(null)} save={config => edit(config, editing.id)} />
      )}
      {tokenInstance && <InstanceTokens instance={tokenInstance} close={() => setTokenInstance(null)} />}
      {confirm && (
        <Modal
          title={
            confirm.action === 'restart'
              ? t('Restart {{name}}?', {
                  name: confirm.target.id === 'default' ? t(confirm.target.name) : confirm.target.name,
                })
              : confirm.action === 'stop'
                ? t('Stop generation service?')
                : t('Remove instance?')
          }
          close={() => setConfirm(null)}
        >
          <div className="modal-body">
            <p className="prompt-text">
              {confirm.action === 'restart'
                ? t(
                    'ComfyUI will be unavailable briefly. Wait for current tasks to finish before restarting.',
                  )
                : confirm.action === 'stop'
                  ? t('Ongoing tasks may be interrupted.')
                  : t('The connection settings for “') +
                    confirm.target.name +
                    t('” will be removed from the workspace.')}
            </p>
            <div className="actions end wrap">
              <DialogAction icon={X} className="secondary" onClick={() => setConfirm(null)}>
                {t('Cancel')}
              </DialogAction>
              <DialogAction
                icon={{ restart: RotateCw, stop: Square, remove: Trash2 }[confirm.action]}
                className={confirm.action === 'restart' ? 'primary' : 'destructive'}
                onClick={() => void action(confirm.action, confirm.target)}
              >
                {confirm.action === 'restart'
                  ? t('Restart instance')
                  : confirm.action === 'stop'
                    ? t('Stop Service')
                    : t('Remove Instance')}
              </DialogAction>
            </div>
          </div>
        </Modal>
      )}
    </div>
  )
}
