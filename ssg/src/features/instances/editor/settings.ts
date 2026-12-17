import type { Environment, JumpHost, Instance } from '../types'

export interface Candidate {
  url?: string
  device?: string
  directory?: string
  vram_total?: number
  verified?: boolean
}

export interface LocalDiscovery {
  directories: string[]
  services: (Candidate & { url: string })[]
  incomplete?: boolean
  desktop_directories?: string[]
  defaults?: Environment
}

function localKey(url: string) {
  return serviceURL(url).replace(/^http:\/\/(?:localhost|\[::1\])(?=:|$)/i, 'http://127.0.0.1')
}

// One installation can also be a running service. Prefer its live connection.
export function recommendations(found: LocalDiscovery | undefined, saved: Instance[]) {
  if (!found) return { options: [], automatic: false }
  const local = saved.filter(item => item.kind === 'local')
  const addresses = new Set(local.map(item => localKey(item.url)))
  const directories = new Set(local.map(item => item.directory).filter(Boolean))
  const services = found.services.filter(item => !addresses.has(localKey(item.url)))
  for (const item of found.services) if (item.directory) directories.add(item.directory)
  const installed = found.directories.filter(dir => !directories.has(dir)).map(directory => ({ directory }))
  const options: Candidate[] = [...services, ...installed]
  const automatic = !saved.length && !found.incomplete && services.length === 1 && !!services[0].verified
  return { options, automatic }
}

export function environmentName(candidate: Candidate) {
  const path = candidate.directory?.split(/[\\/]/).filter(Boolean) || []
  if (path.at(-1)?.toLowerCase() === 'comfyui' && path.length > 1) {
    if (path.at(-3)?.toLowerCase() === 'comfyui-installs')
      return path.at(-2) === 'ComfyUI' ? 'ComfyUI Desktop' : path.at(-2)
    if (path.at(-2)?.toLowerCase() === 'comfyui_windows_portable') return 'ComfyUI Portable'
    if (path.at(-2)?.toLowerCase().includes('comfyui')) return path.at(-2)
  }
  return path.at(-1)
}

export interface Discovery extends LocalDiscovery {
  defaults: Environment
  new_directory: string
  pythons: { path: string; version: string }[]
  port: number
  gpu: string
  python_download: boolean
  free?: number
}

export type LoginTarget = Pick<JumpHost, 'host' | 'port' | 'username'>
export const defaultTarget: LoginTarget = { host: '', port: 22, username: 'root' }

export function parseLogin(text: string): LoginTarget | null {
  const match = /^ssh\s+(?:-p\s*(\d+)\s+)?([\w.-]+)@([\w.:-]+)(?:\s+-p\s*(\d+))?$/.exec(text.trim())
  if (!match || (match[1] && match[4])) return null
  const port = Number(match[1] || match[4] || 22)
  if (port < 1 || port > 65535 || match[2].startsWith('-') || match[3].startsWith('-')) return null
  if (match[3].includes(':') && !URL.canParse('http://[' + match[3] + ']')) return null
  return { username: match[2], host: match[3], port }
}

export function formatLogin({ host, username, port }: LoginTarget) {
  const command = `ssh -p ${port} ${username}@${host}`
  const parsed = parseLogin(command)
  return parsed?.host === host && parsed.username === username && parsed.port === port ? command : ''
}

export function serviceURL(value: string) {
  const text = value.trim()
  return (/^https?:\/\//i.test(text) ? text : 'http://' + text).replace(/\/+$/, '')
}

export function isLocalService(value: string) {
  try {
    const { hostname } = new URL(serviceURL(value))
    return ['localhost', '127.0.0.1', '[::1]'].includes(hostname)
  } catch {
    return false
  }
}
