import { useTranslation } from '../i18n'
import { windowDragRegion } from '../desktop'
import { autoUpdate, computePosition, flip, offset, size } from '@floating-ui/dom'
import { Check, ChevronDown, LoaderCircle, SearchX, X, type LucideIcon } from 'lucide-react'
import { Fragment, useEffect, useId, useRef, useState, type ComponentPropsWithoutRef, type ReactNode } from 'react'

export function Select({
  id: buttonId,
  label,
  value,
  options,
  onChange,
  placeholder,
  trigger,
  action,
  fitToSpace = false,
  disabled = false,
}: {
  id?: string
  label: string
  value: string
  options: { value: string; label: ReactNode; group?: string; note?: string; lang?: string }[]
  onChange: (value: string) => void
  placeholder?: string
  trigger?: ReactNode
  action?: { label: ReactNode; onClick: () => void }
  fitToSpace?: boolean
  disabled?: boolean
}) {
  const { t } = useTranslation()
  const [open, setOpen] = useState(false)
  const ref = useRef<HTMLDivElement>(null)
  const toggle = useRef<HTMLButtonElement>(null)
  const menu = useRef<HTMLDivElement>(null)
  const id = useId()
  useEffect(() => {
    if (!open) return
    const click = (e: PointerEvent) => {
      if (!ref.current?.contains(e.target as Node)) setOpen(false)
    }
    window.addEventListener('pointerdown', click)
    const options = ref.current?.querySelectorAll<HTMLButtonElement>('[role="option"]')
    const current = Array.from(options || []).find(
      (option) => option.getAttribute('aria-selected') === 'true',
    )
    const initial = current || options?.[0] || ref.current?.querySelector<HTMLButtonElement>('.select-action')
    const button = toggle.current
    const list = menu.current
    let stop: (() => void) | undefined
    if (fitToSpace && button && list && getComputedStyle(list).position !== 'static') {
      let first = true
      stop = autoUpdate(button, list, async () => {
        const { y } = await computePosition(button, list, {
          middleware: [
            offset(4),
            flip({ padding: 4 }),
            size({
              padding: 4,
              apply({ availableHeight }) {
                list.style.setProperty('--available-height', Math.max(0, availableHeight) + 'px')
              },
            }),
          ],
        })
        list.style.top = y + 'px'
        if (first && list.isConnected) {
          first = false
          initial?.focus()
        }
      })
    } else {
      initial?.focus()
    }
    return () => {
      stop?.()
      window.removeEventListener('pointerdown', click)
    }
  }, [open, fitToSpace])
  return (
    <div
      ref={ref}
      className="select"
      onMouseDown={(e) => {
        // WebKit blurs the focused option before a button click can fire.
        if (open && e.button === 0 && (e.target as Element).closest('button')) e.preventDefault()
      }}
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget)) setOpen(false)
      }}
      onKeyDown={(e) => {
        if (e.key === 'Escape' && open) {
          e.preventDefault()
          e.stopPropagation()
          setOpen(false)
          toggle.current?.focus()
        }
        if (['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(e.key)) {
          e.preventDefault()
          if (!open) {
            setOpen(true)
            return
          }
          const buttons = Array.from(
            ref.current?.querySelectorAll<HTMLButtonElement>('[role="option"], .select-action') || [],
          )
          if (!buttons.length) return
          const index = buttons.indexOf(document.activeElement as HTMLButtonElement)
          const next =
            e.key === 'Home'
              ? 0
              : e.key === 'End'
                ? buttons.length - 1
                : (index + (e.key === 'ArrowDown' ? 1 : -1) + buttons.length) % buttons.length
          buttons[next]?.focus()
        }
      }}
    >
      <button
        id={buttonId}
        type="button"
        ref={toggle}
        className="select-toggle"
        aria-label={label}
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls={id}
        disabled={disabled || (!options.length && !action)}
        onClick={() => setOpen(!open)}
      >
        {trigger ?? (options.find((opt) => opt.value === value)?.label || placeholder || t('No options available'))}
        <ChevronDown size={15} />
      </button>
      {open && (
        <div className="select-list" ref={menu}>
          <div id={id} role="listbox" aria-label={label}>
            {options.map((opt, index) => (
              <Fragment key={opt.value}>
                {opt.group && opt.group !== options[index - 1]?.group && (
                  <div role="presentation" className="select-group">{opt.group}</div>
                )}
                <button
                  type="button"
                  role="option"
                  aria-selected={opt.value === value}
                  onClick={() => {
                    onChange(opt.value)
                    setOpen(false)
                    toggle.current?.focus()
                  }}
                >
                  <span lang={opt.lang}>{opt.label}</span>
                  {opt.note && <small>{opt.note}</small>}
                  {opt.value === value && <Check size={15} />}
                </button>
              </Fragment>
            ))}
          </div>
          {action && (
            <button type="button" className="select-action" onClick={() => {
              setOpen(false)
              toggle.current?.focus()
              action.onClick()
            }}>
              {action.label}
            </button>
          )}
        </div>
      )}
    </div>
  )
}

export function DialogAction({
  icon: Icon,
  busy,
  type = 'button',
  disabled,
  children,
  ...props
}: ComponentPropsWithoutRef<'button'> & { icon: LucideIcon; busy?: boolean }) {
  return (
    <button type={type} disabled={busy || disabled} aria-busy={busy} {...props}>
      {busy ? <LoaderCircle size={15} className="spin" aria-hidden="true" /> : <Icon size={15} aria-hidden="true" />}
      {children}
    </button>
  )
}

export function Modal({
  title,
  children,
  close,
  headerAction,
  onEscape = close,
  wide = false,
  className = '',
}: {
  title: string
  children: ReactNode
  close: () => void
  headerAction?: ReactNode
  onEscape?: () => void
  wide?: boolean
  className?: string
}) {
  const { t } = useTranslation()
  const dialog = useRef<HTMLDialogElement>(null)
  const id = useId()
  useEffect(() => {
    const el = dialog.current
    const previous = document.activeElement as HTMLElement | null
    el?.showModal()
    return () => {
      el?.close()
      previous?.focus()
    }
  }, [])
  return (
    <dialog
      ref={dialog}
      className={['modal', wide && 'wide', className].filter(Boolean).join(' ')}
      aria-labelledby={id}
      onCancel={(e) => {
        e.preventDefault()
        e.stopPropagation()
        onEscape()
      }}
      onClick={(e) => {
        if (e.target === e.currentTarget) {
          const box = e.currentTarget.getBoundingClientRect()
          if (
            e.clientX < box.left ||
            e.clientX > box.right ||
            e.clientY < box.top ||
            e.clientY > box.bottom
          )
            close()
        }
      }}
    >
      <header data-tauri-drag-region={windowDragRegion}>
        <h2 id={id}>{title}</h2>
        {headerAction}
        <button type="button" className="icon-button" aria-label={t('Close')} onClick={close}>
          <X size={19} />
        </button>
      </header>
      {children}
    </dialog>
  )
}

export function Empty({
  title,
  detail,
  action,
  icon,
}: {
  title: string
  detail?: string
  action?: ReactNode
  icon?: ReactNode
}) {
  return (
    <div className="empty">
      <div className="empty-icon">{icon || <SearchX size={28} />}</div>
      <h3>{title}</h3>
      {detail && <p>{detail}</p>}
      {action}
    </div>
  )
}
