import {
  AudioLines,
  Cpu,
  Code2,
  Film,
  FolderOpen,
  History,
  Image as ImageIcon,
  LayoutGrid,
  type LucideIcon,
} from 'lucide-react'
import { modes, firstMode, type ToolCategory } from '../features/creation/modes'
import type { Mode } from '../features/creation/types'

type NavItem = { id: string; label: string; icon: LucideIcon; category?: ToolCategory }
export const navGroups: { label: string; items: NavItem[] }[] = [
  {
    label: 'Workspace',
    items: [
      { id: 'home', label: 'Dashboard', icon: LayoutGrid },
      { id: 'library', label: 'Media Library', icon: FolderOpen },
      { id: 'jobs', label: 'Job History', icon: History },
      { id: 'engine', label: 'Creation environments', icon: Cpu },
      { id: 'developer', label: 'Developer Center', icon: Code2 },
    ],
  },
  {
    label: 'Creation Tools',
    items: [
      { id: 'create', label: 'AI Images', icon: ImageIcon, category: 'image' },
      { id: 'video', label: 'AI Video', icon: Film, category: 'video' },
      { id: 'audio', label: 'AI Audio', icon: AudioLines, category: 'audio' },
    ],
  },
]
export const navigation = navGroups.flatMap((group) => group.items)
export function getRoute() {
  const [raw, mode] = location.hash.replace(/^#\/?/, '').split('/')
  if (raw === 'video' || raw === 'audio') return { page: 'create', mode: firstMode[raw] }
  const page = navigation.some((item) => item.id === raw) ? raw : 'home'
  return { page, mode: modes.find((m) => m.id === mode)?.id || ('t2i' as Mode) }
}
