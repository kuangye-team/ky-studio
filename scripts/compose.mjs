import { spawnSync } from 'node:child_process'
import { initEnv } from './init-env.mjs'

initEnv()
const args = process.argv.slice(2)
const profile = ['external', 'gpu'].includes(args[0])
  ? args.shift()
  : process.env.COMPOSE_PROFILES || (process.platform === 'linux' ? 'gpu' : 'external')
if (!args.length) args.push('up', '--build', '-d')

const result = spawnSync('docker', ['compose', '--profile', profile, ...args], { stdio: 'inherit' })
if (result.error) throw result.error
process.exitCode = result.status ?? 1
