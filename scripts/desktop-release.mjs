import { dist, writeManifest } from './desktop-artifacts.mjs'
import { downloadBase, releaseVersion } from './desktop-config.mjs'

const tag = process.env.RELEASE_TAG
if (!tag?.startsWith('v')) throw new Error('Desktop releases require a stable vMAJOR.MINOR.PATCH tag.')
const version = releaseVersion(tag)
writeManifest(dist, version, downloadBase(process.env, version), ['universal-apple-darwin', 'x86_64-pc-windows-msvc'])
