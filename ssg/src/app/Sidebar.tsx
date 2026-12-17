import { useLayoutEffect, useRef } from 'react'
import { useTranslation } from '../shared/i18n'
import { windowDragRegion } from '../shared/desktop'
import { usePreference, usePreferenceKey } from '../shared/preferences'
import { ChevronDown, PanelLeftClose, PanelLeftOpen, Plus, Settings, X } from 'lucide-react'
import BrandWordmark from '../shared/ui/BrandWordmark'
import { modes, toolCategory, type ToolCategory } from '../features/creation/modes'
import { navGroups, type getRoute } from './navigation'

const settingsHints = {
  setup: 'Finish setup',
  installing: 'Installing…',
  available: 'Update available',
  current: 'No updates',
}

type Props = {
  route: ReturnType<typeof getRoute>
  sidebar: boolean
  setSidebar: (open: boolean) => void
  menuClose: React.Ref<HTMLButtonElement>
  openMenus: Record<ToolCategory, boolean>
  setOpenMenus: React.Dispatch<React.SetStateAction<Record<ToolCategory, boolean>>>
  resetDraft: () => void
  openSettings: () => void
  settingsHint: keyof typeof settingsHints
}

export function Sidebar({
  route, sidebar, setSidebar, menuClose, openMenus, setOpenMenus, resetDraft, openSettings, settingsHint,
}: Props) {
  const { t } = useTranslation()
  const currentCategory = toolCategory(route.mode)
  const [desktopCollapsed, setDesktopCollapsed] = usePreference(usePreferenceKey('sidebar', 'collapsed'), false)
  const collapsed = desktopCollapsed && !sidebar
  const hint = t(settingsHints[settingsHint])
  const toggleLabel = collapsed ? t('Expand sidebar') : t('Collapse sidebar')
  const activeTool = useRef<HTMLAnchorElement>(null)

  useLayoutEffect(() => {
    if (!collapsed) activeTool.current?.scrollIntoView({ block: 'nearest' })
  }, [route.page, route.mode, sidebar, collapsed])

  function toggleCategory(category: ToolCategory, button: HTMLButtonElement) {
    if (collapsed) {
      setDesktopCollapsed(false)
      // Restoring earlier sections can push the chosen tools below the fold.
      requestAnimationFrame(() => button.parentElement?.scrollIntoView({ block: 'nearest' }))
    }
    setOpenMenus(old => ({ ...old, [category]: collapsed || !old[category] }))
  }

  return (
    <>
      <button className={'sidebar-mask' + (sidebar ? ' visible' : '')} tabIndex={-1}
        aria-hidden={!sidebar} aria-label={t('Close navigation')} onClick={() => setSidebar(false)} />
      <aside
        id="workspace-menu"
        className={'sidebar' + (sidebar ? ' open' : collapsed ? ' collapsed' : '')}
        role={sidebar ? 'dialog' : undefined}
        aria-modal={sidebar || undefined}
        aria-label={t('Workspace menu')}
        onKeyDown={(event) => {
          if (!sidebar || event.key !== 'Tab') return
          const controls = Array.from(event.currentTarget.querySelectorAll<HTMLElement>('a[href], button'))
            .filter(control => !control.closest('[inert]') && control.getClientRects().length)
          if (!controls.length) return
          const first = controls[0]
          const last = controls[controls.length - 1]
          if (event.shiftKey && document.activeElement === first) {
            event.preventDefault()
            last.focus()
          } else if (!event.shiftKey && document.activeElement === last) {
            event.preventDefault()
            first.focus()
          }
        }}
      >
        <div className="brand-row" data-tauri-drag-region={windowDragRegion}>
          {!collapsed && <a className="brand" href="#/home" onClick={() => setSidebar(false)} aria-label={t('Skiff workspace')}>
            <BrandWordmark />
          </a>}
          <button type="button" className="icon-button sidebar-toggle" title={toggleLabel}
            aria-label={toggleLabel} aria-expanded={!collapsed} aria-controls="sidebar-navigation"
            onClick={() => setDesktopCollapsed(!collapsed)}>
            {collapsed ? <PanelLeftOpen size={18} /> : <PanelLeftClose size={18} />}
          </button>
          <button className="menu-close" ref={menuClose} aria-label={t('Close menu')} onClick={() => setSidebar(false)}>
            <X size={19} />
          </button>
        </div>
        <div className="sidebar-body" id="sidebar-navigation">
          <a className="new-creation" href={'#/create/' + (route.page === 'create' ? route.mode : 't2i')}
            onClick={() => {
              setSidebar(false)
              if (route.page !== 'create') resetDraft()
            }}>
            <Plus size={17} /><span className="sidebar-label">{t('Start creating')}</span>
          </a>
          {navGroups.map((group) => (
            <div className="nav-group" key={group.label}>
              <div className="nav-label">{t(group.label)}</div>
              <nav aria-label={t(group.label)}>
                {group.items.map(({ id, label, icon: Icon, category }) =>
                  category ? (
                    <div key={id} className="nav-branch">
                      <button
                        className={
                          'nav-parent ' + (route.page === 'create' && currentCategory === category ? 'current-branch' : '')
                        }
                        aria-controls={id + '-menu'}
                        aria-expanded={!collapsed && openMenus[category]}
                        onClick={event => toggleCategory(category, event.currentTarget)}
                      >
                        <Icon size={18} />
                        <span className="sidebar-label">{t(label)}</span>
                        <ChevronDown size={14} className={openMenus[category] ? '' : 'folded'} />
                      </button>
                      <div id={id + '-menu'} className="nav-disclosure" data-open={openMenus[category]} inert={collapsed || !openMenus[category]}>
                        <div className="nav-children">
                          {modes.filter((m) => m.kind === category).map((m) => {
                            const current = route.page === 'create' && route.mode === m.id
                            return (
                              <a
                                key={m.id}
                                ref={current ? activeTool : undefined}
                                href={'#/create/' + m.id}
                                className={current ? 'active' : ''}
                                aria-current={current ? 'page' : undefined}
                                onClick={() => {
                                  setSidebar(false)
                                  if (!current) resetDraft()
                                }}
                              >
                                <span>{t(m.title)}</span>
                              </a>
                            )
                          })}
                        </div>
                      </div>
                    </div>
                  ) : (
                    <a
                      className={route.page === id ? 'active' : ''}
                      key={id}
                      href={'#/' + id}
                      aria-current={route.page === id ? 'page' : undefined}
                      onClick={() => setSidebar(false)}
                    >
                      <Icon size={18} />
                      <span className="sidebar-label">{t(label)}</span>
                    </a>
                  ),
                )}
              </nav>
            </div>
          ))}
        </div>
        <div className="sidebar-footer">
          <button type="button" className="sidebar-settings" aria-haspopup="dialog"
            aria-label={t('Settings')} aria-describedby="sidebar-hint"
            onClick={() => {
              setSidebar(false)
              openSettings()
            }}>
            <Settings size={18} aria-hidden="true" />
            <span className="sidebar-label">{t('Settings')}{collapsed && settingsHint !== 'current' && ' · ' + hint}</span>
            <span id="sidebar-hint" className={'sidebar-hint ' + settingsHint}>
              <span className={collapsed ? 'visually-hidden' : undefined}>{hint}</span>
            </span>
          </button>
        </div>
      </aside>
    </>
  )
}
