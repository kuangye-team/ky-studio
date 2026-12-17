import { useSetup } from './queries'
import { queryError } from '../../shared/api/query'
import { useEffect, useEffectEvent, useRef, useState } from 'react'
import { plugins } from './config'
import { Check, CircleAlert, FileText, HeartPulse, LoaderCircle, RefreshCw, Wrench, X } from 'lucide-react'
import { api, message } from '../../shared/api/client'
import type { Engine, Instance } from './types'
import { localizeMessage, useTranslation } from '../../shared/i18n'
import { InstallationProgress } from './InstallationProgress'
import { DialogAction, Modal } from '../../shared/ui'

const checks: Record<string, string> = {
  connection: 'Service connected',
  program: 'ComfyUI files',
  python: 'Python environment',
  packages: 'Required packages',
  gpu: 'Graphics acceleration',
  ...Object.fromEntries(plugins.map(({ id, label }) => [id, label])),
  studio: 'Studio Manager',
  models: 'Model files',
  input: 'Input Media',
  output: 'Generation results',
  space: 'Disk space',
  port: 'Service port',
}

export function InstanceMaintenance({
  instance,
  active,
  engine,
  refresh,
}: {
  instance: Instance
  active: boolean
  engine: Engine | null
  refresh: () => void
}) {
  const { t } = useTranslation()
  const { progress: query, action: setup } = useSetup(instance)
  const progress = query.data
  const [error, setError] = useState('')
  const pollError = queryError(query.error)
  const [confirm, setConfirm] = useState(false)
  const [log, setLog] = useState<string>()
  const [busy, setBusy] = useState(false)
  const url = '/instances/' + instance.id
  const installing = progress?.state === 'install'
  const working = installing || progress?.state === 'check'
  const ready = engine?.status === 'running'
  const local = instance.kind === 'local'
  const logTitle = local ? t('Startup log') : t('Installation log')
  const canRepair = !!instance.setup && !ready && engine?.status !== 'starting' && !engine?.managed && !working
  const onFinished = useEffectEvent(refresh)
  const wasWorking = useRef(false)
  useEffect(() => {
    if (wasWorking.current && progress?.state && !working) onFinished()
    wasWorking.current = working
  }, [progress?.state, working])
  async function run(action: string) {
    setBusy(true)
    setError('')
    setConfirm(false)
    try {
      if (action === 'log') setLog((await api<{ text: string }>(url + '/log')).text)
      else await setup.mutateAsync(action)
    } catch (e) {
      setError(message(e))
    } finally {
      setBusy(false)
    }
  }
  return (
    <section className="env-care">
      <div className="actions wrap">
        <button className="text-button" disabled={busy || working} onClick={() => run('check')}>
          <HeartPulse size={16} />
          {t('Check environment')}
        </button>
        {canRepair && (
          <button className="text-button" disabled={busy} onClick={() => setConfirm(true)}>
            <Wrench size={15} />
            {t('Install or repair')}
          </button>
        )}
        {instance.setup && (
          <button className="text-button" disabled={busy} onClick={() => run('log')}>
            <FileText size={15} />
            {logTitle}
          </button>
        )}
        {active && ready && progress?.state === 'done' && progress.stage === 'start' && (
          <div className="actions wrap">
            <a className="text-button" href="#/create/t2i">
              {t('AI Images')}
            </a>
            <a className="text-button" href="#/video">
              {t('AI Video')}
            </a>
            <a className="text-button" href="#/audio">
              {t('AI Audio')}
            </a>
          </div>
        )}
      </div>
      {progress?.installation && (
        <InstallationProgress progress={progress} startAfterInstall={local} busy={busy} run={run} />
      )}
      {progress?.state === 'check' && (
        <div className="actions" role="status">
          <LoaderCircle size={16} className="spin" />
          {t('Checking environment…')}
        </div>
      )}
      {progress?.checks && (
        <div className="env-checks">
          {Object.entries(progress.checks).map(([key, ok]) => (
            <span key={key} className={ok ? 'ok' : 'warn'}>
              {ok ? <Check size={15} /> : <CircleAlert size={15} />}
              {t(checks[key] || key)}
            </span>
          ))}
        </div>
      )}
      {(error || pollError || (progress?.state !== 'cancelled' && progress?.error)) && (
        <p role="alert" className="inline-message bad">
          {localizeMessage(error || pollError || progress?.error || '', t)}
        </p>
      )}
      {confirm && (
        <Modal title={t('Install or repair')} close={() => setConfirm(false)}>
          <div className="modal-body">
            <p className="prompt-text">
              {local
                ? t('Install missing software and plugins, then start ComfyUI. Your models and creations stay in place.')
                : t('Install missing software and plugins. Your models and creations stay in place. Start ComfyUI on the server after installation.')}
            </p>
            {!instance.setup?.venv && (
              <p className="prompt-text">{t('Repairs will change packages in this Python environment.')}</p>
            )}
            <div className="actions end wrap">
              <DialogAction icon={X} className="secondary" onClick={() => setConfirm(false)}>
                {t('Cancel')}
              </DialogAction>
              <DialogAction icon={Wrench} className="primary" disabled={!canRepair} onClick={() => run('install')}>
                {local ? t('Install and start') : t('Install or repair')}
              </DialogAction>
            </div>
          </div>
        </Modal>
      )}
      {log !== undefined && (
        <Modal title={logTitle} wide close={() => setLog(undefined)}>
          <div className="modal-body">
            <pre className="env-log">{log || (local ? t('No startup log yet.') : t('No installation log yet.'))}</pre>
            <DialogAction icon={RefreshCw} className="secondary" busy={busy} onClick={() => run('log')}>
              {t('Refresh')}
            </DialogAction>
          </div>
        </Modal>
      )}
    </section>
  )
}
