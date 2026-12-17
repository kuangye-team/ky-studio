import { localizeMessage, type Translate, useTranslation } from '../../shared/i18n'
import { useEffect, useRef, useState } from 'react'
import { Check, Copy, Cpu, Folder, FolderOpen } from 'lucide-react'
import type { Instance } from './types'
import { useQuery } from '@tanstack/react-query'
import { instanceKey } from './keys'
import { queryError, resource } from '../../shared/api/query'
import './instance-details.css'

const folders = {
  root: 'Installation Directory',
  input: 'Input Media',
  output: 'Generation results',
  models: 'Model files',
  user: 'User Data',
  custom_nodes: 'Custom Nodes',
  temp: 'Temporary Files',
} as const

type Directory = keyof typeof folders
interface Device {
  name?: string
  type?: string
  vram_total?: number
  vram_free?: number
}
interface Runtime {
  os?: string
  comfyui_version?: string
  python_version?: string
  pytorch_version?: string
  ram_total?: number
  ram_free?: number
  devices: Device[]
}
interface Details {
  paths: Record<Directory, string | null>
  runtime: Runtime | null
  launch: { source: 'running' | 'configured'; args: string[] } | null
}

function memory(t: Translate, locale: string, total?: number, free?: number) {
  const format = (bytes: number) =>
    (bytes / 1024 ** 3).toLocaleString(locale, { maximumFractionDigits: 1 }) + ' GiB'
  if (total == null) return free == null ? '' : t('Available: {{free}}', { free: format(free) })
  return free == null ? format(total) : t('{{total}} (available: {{free}})', { total: format(total), free: format(free) })
}

function RuntimeDetails({ runtime }: { runtime: Runtime | null }) {
  const { t, locale } = useTranslation()
  if (!runtime) return <p className="field-help">{t('View version and device information after connecting to the instance.')}</p>
  const operatingSystems: Record<string, string> = {
    linux: 'Linux', darwin: 'macOS', nt: 'Windows', win32: 'Windows', posix: t('Unix series'),
  }
  const fields = [
    [t('ComfyUI version'), runtime.comfyui_version],
    [t('Operating system'), runtime.os && (operatingSystems[runtime.os.toLowerCase()] || runtime.os)],
    [t('Python version'), runtime.python_version?.split(/\s/)[0]],
    [t('PyTorch version'), runtime.pytorch_version],
    [t('System memory'), memory(t, locale, runtime.ram_total, runtime.ram_free)],
  ].filter(([, value]) => value)
  if (!fields.length && !runtime.devices.length)
    return <p className="field-help">{t('Version or device information is not yet provided for the instance.')}</p>
  return (
    <>
      {fields.length > 0 && (
        <dl className="instance-runtime-fields">
          {fields.map(([label, value]) => (
            <div key={label}>
              <dt>{label}</dt>
              <dd>{value}</dd>
            </div>
          ))}
        </dl>
      )}
      {runtime.devices.map((device, index) => {
        const capacity = memory(t, locale, device.vram_total, device.vram_free)
        return (
          <div className="instance-runtime-device" key={index}>
            <Cpu size={17} aria-label={t('Compute Device')} />
            <div>
              <strong>{device.name || device.type || t('Compute Device')}</strong>
              {capacity && <span>{device.type === 'cpu' ? t('Memory') : t('VRAM')} {capacity}</span>}
            </div>
          </div>
        )
      })}
    </>
  )
}

function PathRow({ folder, path }: { folder: Directory; path: string | null }) {
  const { t } = useTranslation()
  const [feedback, setFeedback] = useState<'copied' | 'manual' | null>(null)
  const value = useRef<HTMLElement>(null)
  const label = t(folders[folder])
  const Icon = folder === 'root' ? FolderOpen : Folder
  useEffect(() => {
    if (feedback !== 'copied') return
    const timer = setTimeout(() => setFeedback(null), 2200)
    return () => clearTimeout(timer)
  }, [feedback])
  async function copy() {
    if (!path) return
    try {
      await navigator.clipboard.writeText(path)
      setFeedback('copied')
    } catch {
      const selection = window.getSelection()
      if (selection && value.current) {
        const range = document.createRange()
        range.selectNodeContents(value.current)
        selection.removeAllRanges()
        selection.addRange(range)
      }
      setFeedback(document.execCommand?.('copy') ? 'copied' : 'manual')
    }
  }
  return (
    <div className={'instance-path' + (folder === 'root' ? ' root' : '')}>
      <dt>
        <Icon size={15} aria-hidden="true" />
        {label}
      </dt>
      <dd>
        <code ref={value}>{path || t('Not provided')}</code>
        {path && (
          <button
            type="button"
            className={'icon-button' + (feedback === 'copied' ? ' copied' : '')}
            aria-label={t('Copy ') + label + t(' path')}
            title={feedback === 'copied' ? t('Copied') : t('Copy ') + label + t(' path')}
            onClick={() => void copy()}
          >
            {feedback === 'copied' ? <Check size={15} /> : <Copy size={14} />}
          </button>
        )}
        {feedback && (
          <span className={feedback === 'copied' ? 'visually-hidden' : 'field-help'} role="status">
            {feedback === 'copied' ? label + t('Path copied') : t('Please manually copy the path.')}
          </span>
        )}
      </dd>
    </div>
  )
}

export default function InstanceDetails({ instance }: { instance: Instance }) {
  const { t } = useTranslation()
  const path = '/instances/' + encodeURIComponent(instance.id) + '/details'
  const query = useQuery(resource<Details>(['details', ...instanceKey(instance)], path))
  const details = query.data
  const error = queryError(query.error)
  const hasPaths = details && Object.values(details.paths).some(Boolean)
  return (
    <section className="engine-panel instance-directories" aria-label={t('Instance Details')}>
      <h2>{t('File location')}</h2>
      {error && (
        <>
          <p className="inline-message bad" role="alert">{localizeMessage(error, t)}</p>
          <button className="small-button" onClick={() => void query.refetch()}>{t('Retry')}</button>
        </>
      )}
      {!details && !error && <p className="field-help" role="status">{t('Reading instance details...')}</p>}
      {details && (
        <>
          {hasPaths ? (
            <dl className="instance-paths">
              {(Object.keys(folders) as Directory[]).map((folder) => (
                <PathRow key={folder} folder={folder} path={details.paths[folder]} />
              ))}
            </dl>
          ) : (
            <p className="field-help">
              {t('Open \'Edit Instance\' and test the connection to find the installation folder.')}
            </p>
          )}
          <div className="instance-runtime">
            <h2>{t('Startup arguments')}</h2>
            {details.launch ? <>
              <p className="field-help">{details.launch.source === 'running' ? t('Arguments used for this startup') : t('Arguments to use when starting from the workspace next time')}</p>
              {details.launch.args.length ? <div className="launch-args">{details.launch.args.map((arg, index) =>
                <code key={index}>{arg}</code>)}</div> : <p className="field-help">{t('Use ComfyUI default settings.')}</p>}
            </> : <p className="field-help">{t('After connecting the instance, you can view its provided startup arguments here.')}</p>}
          </div>
          <div className="instance-runtime">
            <h2>{t('Runtime environment')}</h2>
            <RuntimeDetails runtime={details.runtime} />
          </div>
        </>
      )}
    </section>
  )
}
