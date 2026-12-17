import { fileURLToPath } from 'node:url'
import { runnerImport } from 'vite'

// Resolve the app's TypeScript and JSON imports without mounting React.
export async function load(name) {
  const path = fileURLToPath(new URL('../src/' + name + '.ts', import.meta.url))
  return (await runnerImport(path, { configFile: false })).module
}
