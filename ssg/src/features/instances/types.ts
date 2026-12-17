export type Scene = 'standard' | 'autodl-container' | 'autodl-app'
export interface JumpHost {
  host: string
  port: number
  username: string
  auth: 'password' | 'key'
  private_key?: string
  has_key?: boolean
  has_password?: boolean
  password?: string
}

export interface Environment {
  models: string
  input: string
  output: string
  python: string
  python_source: string
  torch_source: string
  pip: string
  network: string
  venv: boolean
  lan: boolean
  managed: boolean
  auto_start: string
  idle_minutes: number
}

export interface InstanceConfig {
  setup?: Environment | null
  name: string
  kind: 'local' | 'remote'
  url: string
  directory: string
  launch_args: string
  ssh: JumpHost | null
}

export interface Instance extends InstanceConfig {
  scene: Scene
  id: string
  file_paths: Record<string, string>
}

export interface InstanceList {
  active_id: string
  instances: Instance[]
}

export interface Engine {
  scene?: Scene
  instance_id: string
  name: string
  status: 'running' | 'starting' | 'stopped' | 'error'
  managed: boolean
  can_start: boolean
  can_stop: boolean
  can_restart: boolean
  message: string
  vram_total: number | null
  vram_free: number | null
  device: string | null
  url: string
}

export interface Progress {
  state: string
  stage: string
  installation: boolean
  plugin: string
  error: string
  checks: Record<string, boolean> | null
  paused: boolean
  waiting: boolean
  cancel: boolean
  activity: { kind: string; source: string; package: string; downloaded: number; total: number }
}
