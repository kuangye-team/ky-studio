import { pip, python, torch } from '../config'
import { useState } from 'react'
import { FolderOpen, RotateCcw } from 'lucide-react'
import FolderPicker from './FolderPicker'
import type { Environment } from '../types'
import { useTranslation } from '../../../shared/i18n'
import { DialogAction, Select } from '../../../shared/ui'
import type { Discovery } from './settings'
import { networkModes, NetworkNote } from '../plugins/ManagerNetwork'

function sourceOptions(sources: { id: string; label: string }[]) {
  return { auto: 'Automatic', ...Object.fromEntries(sources.map(({ id, label }) => [id, label])) }
}

export function FolderField({
  label,
  value,
  change,
  required = false,
}: {
  label: string
  value: string
  change: (v: string) => void
  required?: boolean
}) {
  const { t } = useTranslation()
  const [open, setOpen] = useState(false)
  return (
    <div className="field">
      <span className="field-label">{t(label)}</span>
      <div className="folder-line">
        <input
          aria-label={t(label)}
          required={required}
          value={value}
          onChange={(e) => change(e.target.value)}
        />
        <DialogAction
          icon={FolderOpen}
          className="secondary"
          onClick={() => setOpen(true)}
          aria-label={t('Choose folder')}
        />
      </div>
      {open && (
        <FolderPicker
          value={value}
          close={() => setOpen(false)}
          choose={(path) => {
            change(path)
            setOpen(false)
          }}
        />
      )}
    </div>
  )
}

export function EnvironmentFields({
  discovery,
  settings: s,
  change,
  args,
  setArgs,
  installing,
  port,
  setPort,
}: {
  discovery?: Discovery
  settings: Environment
  change: (patch: Partial<Environment>) => void
  args: string
  setArgs: (v: string) => void
  installing: boolean
  port: string
  setPort: (v: string) => void
}) {
  const { t } = useTranslation()
  const [manual, setManual] = useState(false)
  const managedPython = s.managed && s.venv && discovery?.python_download
  const standalone = !manual && !s.python && (managedPython || s.python_source)
  function select(label: string, value: string, opts: Record<string, string>, update: (v: string) => void, hint?: string) {
    return (
      <div className="field">
        <span className="field-label">{t(label)}</span>
        <Select
          fitToSpace
          label={t(label)}
          value={value}
          options={Object.entries(opts).map(([value, label]) => ({ value, label: t(label) }))}
          onChange={update}
        />
        {hint && <span className="field-help">{hint}</span>}
      </div>
    )
  }
  const startup = (
    <div className="env-columns">
      {select(
        'Start automatically',
        s.auto_start || 'manual',
        { manual: 'Start manually', open: 'When opening the workspace', generate: 'On first generation' },
        (v) => change({ auto_start: v }),
      )}
      {select(
        'Stop when idle',
        String(s.idle_minutes),
        { '0': 'Never', '15': '15 minutes', '30': '30 minutes', '60': '1 hour', '120': '2 hours' },
        (v) => change({ idle_minutes: Number(v) }),
      )}
    </div>
  )
  const options = Object.fromEntries(
    (discovery?.pythons || []).map((p) => [p.path, 'Python ' + p.version + ' · ' + p.path]),
  )
  if (s.python && !options[s.python]) options[s.python] = s.python
  return (
    <>
      <details className="env-expand">
        <summary>{t('Model and media folders')}</summary>
        <p className="field-help">
          {t('Share models, inputs and results across installations. Existing files stay in place.')}
        </p>
        {(['models', 'input', 'output'] as const).map((key) => (
          <FolderField
            key={key}
            label={{ models: 'Model files', input: 'Input Media', output: 'Generation results' }[key]}
            value={s[key]}
            change={(value) => change({ [key]: value })}
          />
        ))}
        {discovery && (
          <DialogAction
            icon={RotateCcw}
            className="text-button"
            onClick={() => {
              const { models, input, output } = discovery.defaults
              change({ models, input, output })
            }}
          >
            {t('Use ComfyUI-Shared')}
          </DialogAction>
        )}
      </details>
      <details className="env-expand">
        <summary>{t('Advanced settings')}</summary>
        {select(
          'Python environment',
          manual ? 'manual' : standalone ? 'download' : s.python,
          {
            ...(managedPython ? {} : { '': 'Choose automatically' }),
            ...options,
            manual: 'Enter a path',
            ...(discovery?.python_download
              ? { download: t('Install Python {{version}}', { version: python.version }) }
              : {}),
          },
          (v) => {
            setManual(v === 'manual')
            change({
              python: ['manual', 'download'].includes(v) ? '' : v,
              python_source: v === 'download' ? 'auto' : '',
            })
          },
        )}
        {manual && (
          <label className="field">
            <span className="field-label">{t('Python executable')}</span>
            <input required value={s.python} onChange={(e) => change({ python: e.target.value })} />
          </label>
        )}
        <div className="env-columns">
          {select(
            'Runtime',
            s.venv ? 'yes' : 'no',
            { yes: 'Isolated environment (venv)', no: 'Use existing environment' },
            (v) => change({ venv: v === 'yes' }),
          )}
          {standalone &&
            select(
              'Python download source',
              s.python_source || 'auto',
              sourceOptions(python.sources),
              (v) => change({ python_source: v }),
            )}
        </div>
        {!s.venv && (
          <p className="field-help">{t('Repairs will change packages in this Python environment.')}</p>
        )}
        <div className="env-columns">
          {select(
            'Package source (pip and uv)',
            s.pip || pip.default,
            sourceOptions(pip.sources),
            (v) => change({ pip: v }),
            t('If a package download fails, setup automatically tries other sources.'),
          )}
          {select(
            'PyTorch download source',
            s.torch_source || 'auto',
            sourceOptions(torch.sources),
            (v) => change({ torch_source: v }),
          )}
        </div>
        <div className="env-columns">
          <label className="field">
            <span className="field-label">{t('Service port')}</span>
            <input
              type="number"
              required
              min={1}
              max={65535}
              value={port}
              onChange={(e) => setPort(e.target.value)}
            />
          </label>
          {installing && select(
            'Plugin manager network',
            s.network,
            { ...networkModes, keep: 'Use Manager defaults' },
            (network) => change({ network }),
          )}
        </div>
        {installing && <NetworkNote mode={s.network} />}
        {startup}
        <label className="ssh-switch">
          <input type="checkbox" checked={s.lan} onChange={(e) => change({ lan: e.target.checked })} />
          {t('Allow other devices to access ComfyUI')}
        </label>
        {s.lan && (
          <p className="field-help">
            {t('This opens the service on all network interfaces. Use only on a trusted network.')}
          </p>
        )}
        <label className="ssh-switch">
          <input
            type="checkbox"
            checked={/(^|\s)--lowvram(\s|$)/.test(args)}
            onChange={(e) =>
              setArgs(
                e.target.checked
                  ? (args + ' --lowvram').trim()
                  : args.replace(/(^|\s)--lowvram(?=\s|$)/g, '').trim(),
              )
            }
          />
          {t('Reduce graphics memory use')}
        </label>
        <label className="field">
          <span className="field-label">{t('Startup arguments (optional)')}</span>
          <input
            value={args}
            onChange={(e) => setArgs(e.target.value)}
            maxLength={4096}
            spellCheck={false}
          />
        </label>
      </details>
    </>
  )
}
