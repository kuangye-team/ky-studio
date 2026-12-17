import type { Progress } from './types'
import { Check, ChevronDown, CircleAlert, CirclePause, LoaderCircle, X } from 'lucide-react'
import { pip, plugins, python, torch } from './config'
import { formatSize } from '../../shared/utils/format'
import { useTranslation } from '../../shared/i18n'

const installSteps = [
  ['python', 'Prepare Python', 'Checking for a suitable Python installation.'],
  ['program', 'Prepare ComfyUI', 'Checking the installation folder and available space.'],
  ['environment', 'Set up the environment', 'Preparing the tools needed to install components.'],
  ['torch', 'Set up PyTorch', 'Checking graphics support and installed components.'],
  ['packages', 'Install required components', 'Preparing the components ComfyUI needs.'],
  ['plugins', 'Install plugins', 'Checking installed plugins…'],
  ['folders', 'Prepare folders', 'Setting up folders for models, inputs and results.'],
]
const installAndStartSteps = [
  ...installSteps,
  ['start', 'Start ComfyUI', 'Waiting for ComfyUI to connect.'],
]

const sources = new Map(
  [...pip.sources, ...torch.sources, ...python.sources].map((s) => [new URL(s.url).hostname, s.label]),
)
sources.set('cdn.kuangye.team', 'Skiff')
function Activity({ progress, fallback }: { progress: Progress; fallback: string }) {
  const { t } = useTranslation()
  const { kind, source, package: name, downloaded, total } = progress.activity
  const descriptions: Record<string, string> = {
    testing: 'Comparing download speeds…',
    unpack: 'Verifying and unpacking files…',
    download: 'Downloading',
    resolve: 'Checking required components',
    cached: 'Using saved files',
    install: 'Installing downloaded components…',
  }
  const bytes = kind === 'download' && downloaded > 0
  return (
    <div className="env-activity">
      <span>
        {kind === 'missing'
          ? t('Missing component · {{name}}', { name })
          : t(descriptions[kind] || fallback) + (name ? ' ' + name : '')}
      </span>
      {source && <span>{t(sources.get(source) || source)}</span>}
      {bytes && (
        <span>
          {formatSize(downloaded)}
          {total > 0 && ' / ' + formatSize(total)}
        </span>
      )}
    </div>
  )
}

export function InstallationProgress({
  progress: p,
  startAfterInstall,
  busy,
  run,
}: {
  progress: Progress
  startAfterInstall: boolean
  busy: boolean
  run: (action: string) => void
}) {
  const { t } = useTranslation()
  const steps = startAfterInstall ? installAndStartSteps : installSteps
  const index = steps.findIndex(([id]) => id === (p.stage === 'runtime' ? 'python' : p.stage))
  if (index < 0) return null
  const active = p.state === 'install'
  const done = p.state === 'done'
  const failed = p.state === 'failed'
  const waiting = active && p.waiting
  const Icon = done ? Check : failed ? CircleAlert : !active ? X : waiting ? CirclePause : LoaderCircle
  const status = done
    ? 'Installation complete'
    : failed
      ? 'Installation failed'
      : !active
        ? 'Installation cancelled'
        : waiting
          ? 'Installation paused'
          : 'Installing ComfyUI'
  const completed = index + Number(done || waiting)
  const next = steps[index + 1]
  const plugin = plugins.findIndex(({ id }) => id === p.plugin)
  return (
    <div className={'env-progress ' + p.state}>
      <div className="env-progress-head" role="status">
        <Icon size={17} className={active && !waiting ? 'spin' : ''} />
        <strong>{t(status)}</strong>
        <span>{t('Step {{step}} of {{total}}', { step: index + 1, total: steps.length })}</span>
      </div>
      <div className="env-track" aria-hidden="true">
        {steps.map(([id], i) => (
          <span key={id} className={i < completed ? 'complete' : i === index ? 'current' : ''} />
        ))}
      </div>
      {!done && (
        <>
          <strong>
            {t(steps[index][1])}
            {plugin >= 0 && ` · ${plugins[plugin].label} (${plugin + 1}/${plugins.length})`}
          </strong>
          {((active && !waiting) || (failed && p.activity.kind === 'missing')) && (
            <Activity progress={p} fallback={steps[index][2]} />
          )}
          {p.state === 'cancelled' && p.activity.package && (
            <div className="env-activity">{t('Last component · {{name}}', { name: p.activity.package })}</div>
          )}
          {active && (p.cancel || (p.paused && !waiting)) && (
            <div className="env-activity">
              {t(p.cancel ? 'Stopping after this step' : 'Pause after this step')}
            </div>
          )}
          {active && next && !p.cancel && (
            <div className="env-next">{t('Next up · {{step}}', { step: t(next[1]) })}</div>
          )}
        </>
      )}
      <div className="env-progress-footer">
        {active && !p.cancel && p.stage !== 'start' && (
          <div className="actions">
            <button
              className="text-button"
              disabled={busy}
              onClick={() => run(p.paused ? 'resume' : 'pause')}
            >
              {t(p.paused ? 'Resume' : 'Pause')}
            </button>
            <button className="text-button" disabled={busy} onClick={() => run('cancel')}>
              {t('Cancel')}
            </button>
          </div>
        )}
        <details>
          <summary>
            {t('Installation steps')}
            <ChevronDown size={14} />
          </summary>
          <ol>
            {steps.map(([id, label], i) => (
              <li key={id} aria-current={i === index && !done ? 'step' : undefined}>
                <span>{i < completed ? <Check size={14} /> : i + 1}</span>
                {t(label)}
              </li>
            ))}
          </ol>
        </details>
      </div>
    </div>
  )
}
