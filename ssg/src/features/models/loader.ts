// Keep a real subfolder named "models" or like its category relative to the loader.
export function loaderSetting(file: { directory: string }, path: string) {
  const first = path.split('/')[0]
  return first === 'models' || first === file.directory ? './' + path : path
}

export function fileSetting(file: { directory: string; automatic_path?: string }, path: string) {
  return path === file.automatic_path ? '' : loaderSetting(file, path)
}
