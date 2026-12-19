import { useQuery, useQueryClient } from '@tanstack/react-query'
import { commit, queryError, resource } from '../../../shared/api/query'
import { localizeMessage, useTranslation } from '../../../shared/i18n'
import { useEffect, useRef, useState } from 'react'
import type { Engine } from '../types'
import { CloudDownload, Download, FolderSearch, LoaderCircle, Power, Puzzle, RefreshCw, RotateCcw, X } from 'lucide-react'
import { api, message, post } from '../../../shared/api/client'
import { DialogAction, Modal } from '../../../shared/ui'
import ManagerNetwork, { type NetworkStatus } from './ManagerNetwork'
import './instance-plugins.css'

type PluginStatus = 'enabled' | 'disabled' | 'missing' | 'installed' | 'pending' | 'unknown'
const actions = {
  online_install: { label: 'Install online', icon: CloudDownload },
  online_reinstall: { label: 'Reinstall online', icon: CloudDownload },
  install: { label: 'Install offline', icon: Download },
  enable: { label: 'Enable', icon: Power },
  reinstall: { label: 'Reinstall offline', icon: RotateCcw },
}
type PluginAction = keyof typeof actions
interface Inventory {
  plugins: Plugin[]
  network: NetworkStatus
}
interface Plugin {
  id: string
  required: boolean
  name: string
  version?: string
  registry_version?: string
  status: PluginStatus
  can_online_install: boolean
  can_online_reinstall: boolean
  online_reason?: string
  offline_reason?: string
  can_install: boolean
  can_enable: boolean
  can_reinstall: boolean
  message: string
}

function pluginActions(plugin: Plugin): PluginAction[] {
  if (!plugin.required) return []
  const options: PluginAction[] = ['missing', 'unknown'].includes(plugin.status)
    ? ['online_install', 'install']
    : ['online_reinstall', 'reinstall']
  if (plugin.can_enable) options.unshift('enable')
  return options
}

const statusLabels: Record<PluginStatus, string> = {
  enabled: 'Enabled',
  installed: 'Installed',
  disabled: 'Disabled',
  missing: 'Not installed',
  pending: 'Waiting to take effect',
  unknown: 'Pending confirmation',
}

export default function InstancePlugins({ instanceId, status, visible }: {
  instanceId: string
  status?: Engine['status']
  visible: boolean
}) {
  const { t } = useTranslation()
  const client = useQueryClient()
  const [busy, setBusy] = useState<{ id: string; action: PluginAction }>()
  const [confirm, setConfirm] = useState<{ plugin: Plugin; action: 'reinstall' | 'online_reinstall' }>()
  const [actionError, setError] = useState('')
  const [saving, setSaving] = useState(false)
  const url = '/instances/' + encodeURIComponent(instanceId) + '/plugins'

  const key = ['plugins', instanceId]
  const query = useQuery({
    ...resource<Inventory>(key, url),
    enabled: visible, staleTime: 15000, gcTime: 0, refetchOnMount: 'always',
  })
  const wasRunning = useRef<boolean | undefined>(undefined)
  useEffect(() => {
    if (!status) return
    const running = status === 'running'
    if (wasRunning.current !== undefined && wasRunning.current !== running) {
      void client.invalidateQueries({ queryKey: ['plugins', instanceId] })
    }
    wasRunning.current = running
  }, [client, instanceId, status])
  const plugins = query.data?.plugins ?? []
  const checking = query.isFetching
  const blocked = checking || !!busy || saving
  const error = actionError || queryError(query.error)

  async function saveNetwork(mode: string) {
    if (blocked) return false
    setSaving(true)
    setError('')
    try {
      await api(url + '/network', { ...post({ mode }), method: 'PUT' })
      await query.refetch()
      return true
    } catch (e) {
      setError(message(e))
      return false
    } finally {
      setSaving(false)
    }
  }

  async function apply(plugin: Plugin, action: PluginAction) {
    setConfirm(undefined)
    setBusy({ id: plugin.id, action })
    setError('')
    try {
      const updated = await api<Plugin>(url + '/' + plugin.id + '/' + action, { method: 'POST' })
      commit<Inventory | undefined>(client, key, old => old && ({
        ...old,
        plugins: old.plugins.map(item => item.id === updated.id ? updated : item),
      }))
    } catch (e) {
      setError(plugin.name + ' · ' + localizeMessage(message(e), t))
    } finally {
      setBusy(undefined)
    }
  }

  if (!visible) return null

  return (
    <section className="engine-panel instance-plugins" aria-label={t('Instance plugins')}>
      <div className="panel-heading">
        <h2>{t('Instance plugins')}</h2>
        <button className="small-button" disabled={blocked} onClick={() => { setError(''); void query.refetch() }}>
          <RefreshCw size={14} className={checking ? 'spin' : ''} />
          {checking ? t('Checking…') : t('Check plugins')}
        </button>
      </div>
      {query.data && (
        <ManagerNetwork
          status={query.data.network}
          disabled={blocked}
          saving={saving}
          save={saveNetwork}
        />
      )}
      {error && (
        <p className="inline-message bad" role="alert">
          {localizeMessage(error, t)}
        </p>
      )}
      {checking && !plugins.length && (
        <p className="field-help" role="status">
          {t('Reading plugin status…')}
        </p>
      )}
      {[true, false].map((required) => {
        const group = plugins.filter((p) => p.required === required)
        return (
          group.length > 0 && (
            <div key={String(required)} className="plugin-group">
              <h3>{required ? t('Required plugin') : t('Other installed plugins')}</h3>
              {required && (
                <p className="field-help">
                  {t('Online installation uses ComfyUI-Manager. Offline installation uses the local folder or SSH and may still download files.')}
                </p>
              )}
              <ul className="instance-plugin-list">
                {group.map((plugin) => {
                  const Icon = plugin.id === 'comfyui-manager' ? Puzzle : FolderSearch
                  const available = pluginActions(plugin)
                  return (
                    <li key={plugin.id} className="instance-plugin-row">
                      <span className="instance-icon">
                        <Icon size={18} />
                      </span>
                      <div className="instance-plugin-info">
                        <strong>{plugin.name}</strong>
                        {plugin.version && <span className="plugin-version">v{plugin.version}</span>}
                        <span className={'plugin-state ' + plugin.status} role="status">
                          {t(statusLabels[plugin.status])}
                        </span>
                        {plugin.message && plugin.status !== 'enabled' && <p className="field-help">{localizeMessage(plugin.message, t)}</p>}
                        {plugin.online_reason && (
                          <p className="field-help">{localizeMessage(plugin.online_reason, t)}</p>
                        )}
                      </div>
                      {available.length > 0 && (
                        <div className="instance-plugin-actions">
                          {available.map((action) => {
                            const running = busy?.id === plugin.id && busy.action === action
                            const ActionIcon = running ? LoaderCircle : actions[action].icon
                            const label = t(actions[action].label)
                            const reason = action.startsWith('online_') ? plugin.online_reason
                              : action !== 'enable' && plugin.offline_reason
                            return (
                              <button
                                key={action}
                                className="small-button"
                                disabled={blocked || !plugin[`can_${action}`]}
                                title={reason ? localizeMessage(reason, t) : undefined}
                                aria-label={label + ' ' + plugin.name}
                                onClick={() =>
                                  action === 'reinstall' || action === 'online_reinstall'
                                    ? setConfirm({ plugin, action })
                                    : void apply(plugin, action)
                                }
                              >
                                <ActionIcon size={14} className={running ? 'spin' : ''} />
                                {running ? label + t(' in progress…') : label}
                              </button>
                            )
                          })}
                        </div>
                      )}
                    </li>
                  )
                })}
              </ul>
            </div>
          )
        )
      })}
      {confirm && (
        <Modal
          title={t('Reinstall {{plugin}}?', { plugin: confirm.plugin.name })}
          close={() => setConfirm(undefined)}
        >
          <div className="modal-body">
            <p className="prompt-text">
              {confirm.action === 'online_reinstall'
                ? confirm.plugin.registry_version
                  ? t('Manager will install version {{version}} of this plugin. Back up local changes first.', {
                      version: confirm.plugin.registry_version,
                    })
                  : t('Manager will replace this plugin with the latest registry release. Back up local changes first.')
                : confirm.plugin.id === 'comfyui-manager'
                  ? t(
                      'The Manager version recommended by ComfyUI will be installed. Any existing Manager folder will be backed up.',
                    )
                  : t(
                      'The current plugin folder will be backed up and replaced. This may update shared components.',
                    )}
            </p>
            <p className="prompt-text">
              {confirm.plugin.status === 'disabled' && confirm.plugin.id !== 'comfyui-manager'
                ? t('Reinstalling will enable the plugin. Restart ComfyUI to load it.')
                : t('Restart ComfyUI after reinstalling to use the new files.')}
            </p>
            <div className="actions end wrap">
              <DialogAction icon={X} className="secondary" onClick={() => setConfirm(undefined)}>
                {t('Cancel')}
              </DialogAction>
              <DialogAction icon={actions[confirm.action].icon} className="primary" onClick={() => void apply(confirm.plugin, confirm.action)}>
                {t(actions[confirm.action].label)}
              </DialogAction>
            </div>
          </div>
        </Modal>
      )}
    </section>
  )
}
