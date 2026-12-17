import type { Instance } from './types'

export const registry = ['instances']

export function instanceKey(instance?: Instance) {
  if (!instance) return []
  const { id, url, kind, scene, directory, launch_args, ssh, setup } = instance
  const connection = ssh && { host: ssh.host, port: ssh.port, username: ssh.username, auth: ssh.auth }
  return [id, { url, kind, scene, directory, launch_args, connection, setup }]
}

export const engineKey = (instance?: Instance) => ['engine', ...instanceKey(instance)]
export const setupKey = (instance: Instance) => ['setup', ...instanceKey(instance)]
