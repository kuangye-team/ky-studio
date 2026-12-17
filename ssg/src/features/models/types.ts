export interface WorkflowFileChoice {
  license_names?: Record<string, string[]>
  unverified_paths?: string[]
  id: string
  label: string
  directory: string
  path: string
  options: string[]
  recommendations: string[]
  additional_paths?: string[]
  exists: boolean | null
  selected_recommendation?: boolean
  precision?: string
  precisions?: Record<string, string>
  plugins?: Record<string, string>
  companion_of?: string
  companions?: Record<string, ModelFile>
  size_bytes?: number | null
  sizes: Record<string, number>
  automatic_path?: string
}

export interface VoiceModelPackage {
  id: string
  label: string
  filename: string
  directory: string
  path: string
  artifact_id?: string
  voice_version: string
  size_bytes?: number
  exists: boolean | null
  display_folder?: string
}

export interface ModelFile extends WorkflowFileChoice {
  bit?: number
  bits?: Record<string, number>
  filename: string
  automatic_path: string
}

export interface DownloadDetails {
  public_path: string | null
  download_urls: { label: string; url: string; project: string; size_bytes: number; files?: Record<string, string> }[]
  public_link_command: string | null
}
