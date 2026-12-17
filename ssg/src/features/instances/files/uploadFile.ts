import { api } from '../../../shared/api/client'

export function uploadInstanceFile(
  url: string, revision: string, folder: string, file: File, name = file.name,
) {
  const body = new FormData()
  body.append('folder', folder)
  body.append('file', file, name)
  return api(url + '/upload', { method: 'POST', body, headers: { 'If-Match': revision } })
}
