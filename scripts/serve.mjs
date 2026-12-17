import concurrently from 'concurrently'
import { initEnv } from './init-env.mjs'

initEnv()
// The web server also needs the configured API port for its proxy.
process.loadEnvFile('api/.env.local')
if (!process.env.STUDIO_DATA_DIR) process.env.STUDIO_DATA_DIR = './data/dev'

const target = process.argv[2]
const server = 'cargo run --locked --manifest-path api/Cargo.toml --bin studio-server'
const commands = [
  { name: 'api', command: server },
  { name: 'ssg', command: 'npm --prefix ssg run dev' },
]
// The release server serves both the API and the built web app.
const selected = target === 'preview'
  ? [{ name: 'api', command: server + ' --release' }]
  : commands.filter(({ name }) => !target || name === target)

const { result } = concurrently(selected, { killOthersOn: ['failure', 'success'] })
await result.catch(() => { process.exitCode = 1 })
