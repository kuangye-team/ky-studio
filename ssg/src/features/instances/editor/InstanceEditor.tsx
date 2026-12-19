import { useQuery } from '@tanstack/react-query'
import { resource } from '../../../shared/api/query'
import { localizeMessage, useTranslation } from '../../../shared/i18n'
import { useEffect, useState, type FormEvent } from 'react'
import {
  ArrowLeft,
  Cable,
  Check,
  Download,
  Laptop,
  Save,
  Upload,
} from 'lucide-react'
import { api, message, post } from '../../../shared/api/client'
import type { Environment, Instance, InstanceConfig, JumpHost, Scene } from '../types'
import { sceneLabel } from '../scenes'
import { defaultServiceURL, pip } from '../config'
import { DialogAction, Modal, Select } from '../../../shared/ui'
import { EnvironmentFields, FolderField } from './EnvironmentFields'
import { defaultTarget, isLocalService, serviceURL, type Discovery, type LocalDiscovery } from './settings'
import SSHLogin from './SSHLogin'

const heading = {
  install: 'Install ComfyUI',
  existing: 'Use an existing installation',
  link: 'Connect to ComfyUI',
}
export type Step = keyof typeof heading
const initial: Environment = {
  models: '',
  input: '',
  output: '',
  python: '',
  python_source: '',
  torch_source: 'auto',
  pip: pip.default,
  venv: false,
  network: '',
  managed: false,
  lan: false,
  auto_start: 'manual',
  idle_minutes: 0,
}

export default function InstanceEditor({
  instance,
  add,
  save,
  close,
}: {
  instance?: Instance
  add?: { step: Step; first: boolean; discovery?: Discovery; local?: LocalDiscovery; directory?: string; back: () => void }
  save: (config: InstanceConfig, install: boolean) => Promise<void>
  close: () => void
}) {
  const { t } = useTranslation()
  const step = add?.step ?? (instance?.kind === 'local' && instance.directory ? 'existing' : 'link')
  const install = step === 'install'
  const discoveryQuery = useQuery({
    ...resource<Discovery>(['discovery'], '/instances/discover'),
    enabled: !add && instance?.kind !== 'remote', gcTime: 0, refetchOnReconnect: false,
  })
  const discovery = add?.discovery ?? discoveryQuery.data
  const local = discovery ?? add?.local
  function existingSettings(folder: string) {
    return local?.desktop_directories?.includes(folder) && local.defaults ? { ...initial, ...local.defaults } : initial
  }
  const [name, setName] = useState(instance?.name)
  const [url, setUrl] = useState(instance?.url || discovery?.services[0]?.url || defaultServiceURL)
  const [port, setPort] = useState(
    instance ? new URL(instance.url).port || (instance.url.startsWith('https:') ? '443' : '80') : String(discovery?.port || ''),
  )
  const [directory, setDirectory] = useState(instance?.directory || add?.directory ||
    (install ? discovery?.new_directory : step === 'existing' ? discovery?.directories[0] : '') || '')
  const [lookup, setLookup] = useState<'idle' | 'found' | 'manual'>('idle')
  const [args, setArgs] = useState(instance?.launch_args || '')
  const [settings, setSettings] = useState<Environment>(instance?.setup || (install
    ? { ...initial, ...discovery?.defaults, python_source: discovery?.python_download ? 'auto' : '',
        managed: true, venv: true, network: 'public', lan: true }
    : existingSettings(directory)))
  const [tunnel, setTunnel] = useState(!!instance?.ssh)
  const [ssh, setSSH] = useState<JumpHost>(
    instance?.ssh || { ...defaultTarget, auth: 'password' },
  )
  const [keyName, setKeyName] = useState('')
  const [pending, setPending] = useState<'test' | 'save'>()
  const busy = !!pending
  const [error, setError] = useState('')
  const [tested, setTested] = useState('')
  const config = install || step === 'existing'
  const useSSH = step === 'link' && tunnel
  const localAddress = isLocalService(url)
  const remote = step === 'link' && (useSSH || (!!url.trim() && !localAddress))
  const instanceName = name ?? t(config ? 'My computer' : remote ? 'Remote ComfyUI' : 'Local ComfyUI')
  const sameHost =
    instance?.ssh?.host === ssh.host &&
    instance.ssh.username === ssh.username &&
    instance.ssh.port === ssh.port &&
    instance.ssh.auth === ssh.auth
  const found = step === 'link' && !remote
    ? local?.services.find((s) => s.url === serviceURL(url).replace('://localhost:', '://127.0.0.1:'))
    : undefined
  const linkedDirectory = found?.directory || directory.trim()
  function selectDirectory(value: string) {
    if (add && step === 'existing') {
      const before = existingSettings(directory)
      const after = existingSettings(value)
      setSettings(current => ({
        ...current,
        models: current.models === before.models ? after.models : current.models,
        input: current.input === before.input ? after.input : current.input,
        output: current.output === before.output ? after.output : current.output,
      }))
    }
    setDirectory(value)
  }
  const managedRemote = useSSH && localAddress && !!linkedDirectory
  function resetLookup() {
    setLookup('idle')
    setDirectory('')
    setTested('')
    setError('')
  }
  const update = (patch: Partial<Environment>) => setSettings((s) => ({ ...s, ...patch }))
  const patchSSH = (patch: Partial<JumpHost>) => {
    if ('host' in patch || 'port' in patch || 'username' in patch) resetLookup()
    setSSH((s) => ({ ...s, ...patch }))
  }
  useEffect(() => {
    if (discovery && instance?.kind === 'local' && instance.directory && !instance.setup) setSettings(existingSettings(instance.directory))
  }, [discovery, instance])
  async function submit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault()
    if (busy) return
    const test = (e.nativeEvent as SubmitEvent).submitter?.getAttribute('value') === 'test'
    setPending(test ? 'test' : 'save')
    setError('')
    setTested('')
    try {
      if (useSSH && ssh.auth === 'key' && !ssh.private_key && ssh.password)
        throw new Error('Select the private key again to change its passphrase.')
      const { has_key, has_password, ...credentials } = ssh
      const data: InstanceConfig = {
        name: instanceName.trim(),
        kind: remote ? 'remote' : 'local',
        url: config
          ? instance &&
            port === (new URL(instance.url).port || (instance.url.startsWith('https:') ? '443' : '80'))
            ? instance.url
            : 'http://127.0.0.1:' + port
          : serviceURL(url),
        directory: linkedDirectory,
        launch_args: config ? args.trim() : '',
        setup:
          config || managedRemote
            ? { ...settings, managed: settings.managed || install }
            : !remote && linkedDirectory
              ? existingSettings(linkedDirectory)
              : null,
        ssh: useSSH ? credentials : null,
      }
      const detect = step === 'link' && !found?.directory
      if (test || (detect && lookup === 'idle')) {
        const result = await api<{ online: boolean; directory?: string | null; scene?: Scene }>(
          '/instances/probe', post({ profile: data, id: instance?.id }),
        ).catch((error) => {
          if (detect) setLookup('manual')
          throw error
        })
        if (detect) {
          if (result.directory) {
            setLookup('found')
            setDirectory(result.directory)
            data.directory = result.directory
            if (useSSH && localAddress) data.setup = settings
            if (!remote) data.setup = existingSettings(result.directory)
          } else {
            setLookup('manual')
          }
        }
        const label = result.scene && sceneLabel(result.scene)
        setTested(
          result.online
            ? label
              ? t('Connected to {{type}}', { type: t(label) })
              : t('Connected to ComfyUI.')
            : t('Signed in to the server, but could not reach ComfyUI. Check the service address and whether ComfyUI is running.'),
        )
        if (test || !result.directory) return
      }
      await save(data, install)
      close()
    } catch (e) {
      setError(message(e))
    } finally {
      setPending(undefined)
    }
  }
  return (
    <Modal
      title={instance ? t('Edit Instance') : t(heading[step])}
      close={() => {
        if (!busy) close()
      }}
      className={'env-wizard configuring' + (config ? '' : ' linking')}
      headerAction={
        add && (
          <DialogAction
            icon={ArrowLeft}
            className="text-button env-back"
            disabled={busy}
            onClick={add.back}
          >
            {t('Back')}
          </DialogAction>
        )
      }
    >
      <form className="instance-form" onSubmit={submit} onChange={() => setTested('')}>
        <div inert={busy} className="env-fields">
          {config && discovery && (
            <div className="env-detected">
              <strong>
                {discovery.gpu || t('No supported graphics card detected. Generation may be slow.')}
              </strong>
              <small>
                {settings.python_source
                  ? t('Python will be set up automatically')
                  : t(discovery.pythons.length ? 'Python is available' : 'Python is required')}{' '}
                {discovery.free != null &&
                  ' · ' + t('{{size}} GB free', { size: Math.floor(discovery.free / 1024 ** 3) })}
              </small>
            </div>
          )}
          <div className={config ? undefined : 'env-columns'}>
            <label className="field">
              <span className="field-label">{t('Instance name')}</span>
              <input
                required
                maxLength={100}
                value={instanceName}
                onChange={(e) => setName(e.target.value)}
              />
            </label>
            {!config && (
              <label className="field">
                <span className="field-label">
                  {t(useSSH ? 'ComfyUI address seen from the SSH server' : 'ComfyUI service address')}
                </span>
                <input
                  required
                  value={url}
                  placeholder={defaultServiceURL}
                  onChange={(e) => {
                    resetLookup()
                    setUrl(e.target.value)
                  }}
                />
              </label>
            )}
          </div>
          {config && (
            <>
              {step === 'existing' && !!discovery?.directories.length && (
                <div className="field">
                  <Select
                    fitToSpace
                    label={t('Detected installations')}
                    value={directory}
                    placeholder={t('Detected installations')}
                    options={discovery.directories.map((v) => ({ value: v, label: v }))}
                    onChange={selectDirectory}
                  />
                </div>
              )}
              <FolderField
                label="Installation Directory"
                required
                value={directory}
                change={selectDirectory}
              />
              {install && (
                <p className="field-help">
                  {t(
                    'Includes ComfyUI, PyTorch, ComfyUI-Manager, GGUF and Studio Manager. Download models when needed.',
                  )}
                </p>
              )}
            </>
          )}
          {!config && (
            <>
              {!useSSH &&
                local?.services.map((service) => (
                  <button
                    className="env-note env-service"
                    aria-pressed={found === service}
                    key={service.url}
                    type="button"
                    onClick={() => {
                      setUrl(service.url)
                      resetLookup()
                    }}
                  >
                    {found === service ? <Check size={16} /> : <Laptop size={16} />}
                    {[t('Local'), service.device, service.url].filter(Boolean).join(' · ')}
                  </button>
                ))}
              <label className="ssh-switch">
                <input
                  type="checkbox"
                  checked={useSSH}
                  onChange={(e) => {
                    resetLookup()
                    setTunnel(e.target.checked)
                  }}
                />
                {t('SSH connection')}
              </label>
              {useSSH && (
                <div className="ssh-fields">
                  <SSHLogin target={ssh} change={patchSSH} />
                  <div>
                    <div className="field">
                      <span className="field-label">{t('Sign-in method')}</span>
                      <Select
                        fitToSpace
                        label={t('Sign-in method')}
                        value={ssh.auth}
                        onChange={(v) => {
                          patchSSH({
                            auth: v as JumpHost['auth'],
                            password: undefined,
                            private_key: undefined,
                          })
                          setKeyName('')
                          setTested('')
                        }}
                        options={[
                          { value: 'password', label: t('Password') },
                          { value: 'key', label: t('Private key file') },
                        ]}
                      />
                    </div>
                    {ssh.auth === 'key' && (
                      <label className="env-key">
                        <Upload size={16} />
                        {keyName ||
                          t(
                            sameHost && ssh.has_key
                              ? 'Saved key · choose another file'
                              : 'Choose a private key file',
                          )}
                        <input
                          type="file"
                          aria-label={t('Private key file')}
                          required={!keyName && !(sameHost && ssh.has_key)}
                          onChange={async (e) => {
                            const f = e.target.files?.[0]
                            if (!f) return
                            try {
                              if (f.size > 65536)
                                throw new Error('Choose an OpenSSH or PEM private key file.')
                              const key = await f.text()
                              if (!key.startsWith('-----BEGIN ') || !key.includes('PRIVATE KEY-----'))
                                throw new Error('Choose an OpenSSH or PEM private key file.')
                              patchSSH({ private_key: key })
                              setKeyName(f.name)
                              setError('')
                            } catch (e) {
                              setError(message(e))
                              patchSSH({ private_key: undefined })
                              setKeyName('')
                            }
                          }}
                        />
                      </label>
                    )}
                    <label className="field">
                      <span className="field-label">
                        {t(ssh.auth === 'key' ? 'Key passphrase (optional)' : 'Password')}
                      </span>
                      <input
                        type="password"
                        autoComplete="new-password"
                        required={ssh.auth === 'password' && !(sameHost && ssh.has_password)}
                        placeholder={
                          sameHost && ssh.has_password ? t('Leave empty to keep the original password') : ''
                        }
                        value={ssh.password || ''}
                        onChange={(e) => patchSSH({ password: e.target.value })}
                      />
                    </label>
                    <p className="field-help">
                      {t('Login details are encrypted and saved on the workspace computer.')}
                    </p>
                  </div>
                </div>
              )}
              {lookup === 'manual' && !found?.directory ? (
                <label className="field">
                  <span className="field-label">{t('ComfyUI installation directory (optional)')}</span>
                  <input value={directory} onChange={(e) => setDirectory(e.target.value)} />
                  <span className="field-help" role="status">
                    {t('We couldn’t find the installation folder. Enter it here or leave it blank to save the connection.')}
                  </span>
                </label>
              ) : lookup === 'found' || found?.directory ? (
                <div className="env-detected" role="status">
                  <strong>{t('Installation Directory')}</strong>
                  <small>{found?.directory || directory}</small>
                </div>
              ) : null}
            </>
          )}
          {config && (
            <EnvironmentFields
              discovery={discovery}
              settings={settings}
              change={update}
              args={args}
              setArgs={setArgs}
              installing={install}
              port={port}
              setPort={setPort}
            />
          )}
          {install && (
            <p className="field-help">
              {t('Installation may download several GB. Keep the workspace running.')}
            </p>
          )}
        </div>
        {tested && (
          <p className="env-note" role="status">
            <Check size={15} />
            {tested}
          </p>
        )}
        {error && (
          <p className="inline-message bad" role="alert">
            {localizeMessage(error, t)}
          </p>
        )}
        <div className="actions end env-footer">
          {!config && (
            <DialogAction
              icon={Cable}
              type="submit"
              className="secondary"
              value="test"
              busy={pending === 'test'}
              disabled={busy}
            >
              {t('Test connection')}
            </DialogAction>
          )}
          <DialogAction
            icon={install ? Download : Save}
            type="submit"
            value="save"
            className="primary"
            busy={pending === 'save'}
            disabled={busy || (config && !port)}
          >
            {t(install ? 'Install and start' : add?.first && step === 'existing' ? 'Start and use' : 'Save instance')}
          </DialogAction>
        </div>
      </form>
    </Modal>
  )
}
