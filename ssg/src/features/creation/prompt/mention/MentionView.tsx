import { createContext, useContext, useState, type ReactNode } from 'react'
import { CircleAlert, LoaderCircle } from 'lucide-react'
import { useTranslation } from '../../../../shared/i18n'
import { Modal } from '../../../../shared/ui'
import { AssetPreviewDialog } from '../../../assets/AssetPreview'
import { Thumb } from '../../../assets/Preview'
import { parseMentions, type References } from '../../references/mentions'
import './mention.css'

type Target = { label: string; replace?: (label: string) => void }
const MentionContext = createContext<{
  references: References
  open: (target: Target) => void
} | null>(null)

export function MentionProvider({ references, children }: { references: References; children: ReactNode }) {
  const { t } = useTranslation()
  const [target, setTarget] = useState<Target>()
  const close = () => setTarget(undefined)
  const asset = target && references.items.find(item => item.label === target.label)?.asset
  return <MentionContext.Provider value={{ references, open: setTarget }}>
    {children}
    {target && (asset
      ? <AssetPreviewDialog asset={asset} close={close} />
      : <Modal title={target.label} close={close}>
          <div className="modal-body">
            <p>{t('Add the file for {{label}} or change the reference.', { label: target.label })}</p>
            {target.replace && references.items.map(item => item.asset &&
              <button key={item.label} className="mention-option" type="button"
                onClick={() => { close(); target.replace?.(item.label) }}>
                <span className="mention-thumb"><Thumb asset={item.asset} /></span>
                <strong>{item.label}</strong><span>{item.asset.name}</span>
              </button>)}
          </div>
        </Modal>)}
  </MentionContext.Provider>
}

export function MentionButton({ label, replace }: Target) {
  const { t } = useTranslation()
  const { references, open } = useContext(MentionContext)!
  const asset = references.items.find(item => item.label === label)?.asset
  const loading = !asset && references.loading
  const hint = asset ? t('Preview {{name}}', { name: asset.name })
    : loading ? t('Loading media…') : t('Missing file for {{label}}', { label })
  return <button type="button" className="media-mention" contentEditable={false}
    data-mention={label} data-state={asset ? 'matched' : loading ? 'loading' : 'missing'}
    title={hint} aria-label={label + ' · ' + hint} aria-haspopup="dialog" disabled={loading || (!asset && !replace)}
    onMouseDown={event => event.preventDefault()}
    onClick={() => open({ label, replace })}>
    {asset ? <span className="mention-thumb" aria-hidden="true"><Thumb asset={asset} /></span>
      : loading ? <LoaderCircle className="spin" size={13} /> : <CircleAlert size={13} />}
    {label}
  </button>
}

export function PromptContent({ text, references }: { text: string; references: References }) {
  let offset = 0
  const content: ReactNode[] = []
  for (const { label, from, to } of parseMentions(text)) {
    content.push(text.slice(offset, from), <MentionButton key={from} label={label} />)
    offset = to
  }
  return <MentionProvider references={references}>{content}{text.slice(offset)}</MentionProvider>
}
