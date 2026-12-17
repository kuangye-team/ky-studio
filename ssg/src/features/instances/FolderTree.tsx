import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent } from 'react'
import { Check, ChevronRight, Folder, FolderOpen, LoaderCircle } from 'lucide-react'
import './folder-tree.css'

interface FolderTreeProps {
  label: string
  roots: string[]
  branches: Map<string, string[]>
  initialExpanded: Iterable<string>
  value: string
  onChange: (path: string) => void
  writable?: Set<string>
  load?: (path: string) => void
  loading?: Set<string>
}

export default function FolderTree({
  label, roots, branches, initialExpanded, value, onChange, writable, load, loading,
}: FolderTreeProps) {
  const tree = useRef<HTMLDivElement>(null)
  const opening = useRef<string | undefined>(undefined)
  const [focusPath, setFocusPath] = useState(value)
  const [expanded, setExpanded] = useState(() => new Set(initialExpanded))
  const rows: { path: string; parent?: string; level: number; position: number; count: number }[] = []
  function visit(paths: string[], level: number, parent?: string) {
    for (const [index, path] of paths.entries()) {
      rows.push({ path, parent, level, position: index + 1, count: paths.length })
      if (expanded.has(path)) visit(branches.get(path) ?? [], level + 1, path)
    }
  }
  visit(roots, 1)
  const tabStop = rows.some(row => row.path === focusPath) ? focusPath : rows[0]?.path

  useEffect(() => {
    // The enclosing dialog may not have called showModal yet.
    const frame = requestAnimationFrame(() => {
      const selected = tree.current?.querySelector<HTMLElement>('[aria-selected="true"]')
      if (selected && tree.current) tree.current.scrollTop = selected.offsetTop - tree.current.clientHeight / 2
    })
    return () => cancelAnimationFrame(frame)
  }, [])

  // Reveal the start of a branch even when its parent was the last visible row.
  useLayoutEffect(() => {
    const path = opening.current
    const view = tree.current
    const children = path && branches.get(path)
    if (!view || !children) return
    opening.current = undefined
    const row = view.querySelector<HTMLElement>(`button[value="${CSS.escape(path)}"]`)
    if (!row || row.offsetTop > view.scrollTop + view.clientHeight) return
    const bottom = row.offsetTop + row.offsetHeight * (1 + Math.min(2, children.length))
    if (bottom > view.scrollTop + view.clientHeight) view.scrollTop = bottom - view.clientHeight
  }, [expanded, branches])

  function toggle(path: string) {
    const next = new Set(expanded)
    if (next.delete(path)) {
      opening.current = undefined
    } else {
      opening.current = path
      next.add(path)
      if (!branches.has(path)) load?.(path)
    }
    setExpanded(next)
  }

  function navigate(e: KeyboardEvent<HTMLButtonElement>, index: number, branch: boolean) {
    const { path, parent } = rows[index]
    let next: string | undefined
    switch (e.key) {
      case 'ArrowDown': next = rows[index + 1]?.path; break
      case 'ArrowUp': next = rows[index - 1]?.path; break
      case 'Home': next = rows[0]?.path; break
      case 'End': next = rows[rows.length - 1]?.path; break
      case 'ArrowLeft':
        if (branch && expanded.has(path)) toggle(path)
        else next = parent
        break
      case 'ArrowRight':
        if (branch && !expanded.has(path)) toggle(path)
        else next = branches.get(path)?.[0]
        break
      default: return
    }
    e.preventDefault()
    if (next) tree.current?.querySelector<HTMLButtonElement>(`button[value="${CSS.escape(next)}"]`)?.focus()
  }

  return (
    <>
      <div className="folder-tree" role="tree" aria-label={label} ref={tree}>
        {rows.map(({ path, level, position, count }, index) => {
          const children = branches.get(path)
          const branch = children ? children.length > 0 : !!load
          const open = branch && expanded.has(path)
          const selectable = !writable || writable.has(path)
          const selected = path === value
          const busy = loading?.has(path)
          const FolderIcon = open ? FolderOpen : Folder
          const name = level === 1 ? path : path.split(/[\\/]/).pop() || path
          return (
            <button
              type="button"
              role="treeitem"
              key={path}
              value={path}
              title={path}
              aria-label={name}
              aria-level={level}
              aria-posinset={position}
              aria-setsize={count}
              aria-busy={busy}
              aria-selected={selectable ? selected : undefined}
              aria-expanded={branch ? open : undefined}
              tabIndex={path === tabStop ? 0 : -1}
              style={{ paddingInlineStart: `min(${6 + (level - 1) * 15}px, 30%)` }}
              onFocus={() => setFocusPath(path)}
              onKeyDown={(e) => navigate(e, index, branch)}
              onClick={(e) => {
                if (branch && ((e.target as Element).closest('.tree-disclosure') || !selectable)) {
                  toggle(path)
                  return
                }
                if (selectable) onChange(path)
                if (branch && !open) toggle(path)
              }}
            >
              <span className="tree-disclosure">
                {busy ? <LoaderCircle size={14} className="spin" /> : branch && <ChevronRight size={14} />}
              </span>
              <FolderIcon size={16} className="tree-folder-icon" />
              <span className="tree-folder-name">{name}</span>
              {selected && <Check size={14} />}
            </button>
          )
        })}
      </div>
      {value && <div className="folder-selection" role="status"><Folder size={14} />{value}</div>}
    </>
  )
}
