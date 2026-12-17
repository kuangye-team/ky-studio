import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { cp, mkdir, mkdtemp, readFile, readdir, rename, rm, writeFile } from 'node:fs/promises'
import { basename, dirname, join, relative, resolve, sep } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = fileURLToPath(new URL('../', import.meta.url))

export function createArchive(archive, stage, entries) {
  // GNU tar treats a Windows drive letter in the archive name as a remote host.
  const cwd = dirname(archive)
  execFileSync('tar', ['-czf', basename(archive), '-C', relative(cwd, stage), ...entries], {
    cwd, env: { ...process.env, COPYFILE_DISABLE: '1' }, stdio: 'inherit',
  })
}

// The same archive runs on every platform. Keep sources, tests and private files out.
export async function packResources(web, output) {
  output = resolve(output)
  await mkdir(dirname(output), { recursive: true })
  const work = await mkdtemp(join(dirname(output), 'packing-'))
  const stage = join(work, 'contents')
  try {
    for (const [name, source] of [['dist', web], ['shared', join(root, 'shared')], ['api/resources', join(root, 'api/resources')]]) {
      await cp(source, join(stage, name), {
        recursive: true,
        filter: file => !basename(file).startsWith('.') && !['tests', '__pycache__'].includes(basename(file)),
      })
    }
    const { version, entry, style } = JSON.parse(await readFile(join(stage, 'dist/version.json')))
    const files = {}
    for (const file of (await readdir(stage, { recursive: true, withFileTypes: true }))) {
      if (file.isDirectory()) continue
      if (!file.isFile()) throw new Error('Unexpected resource: ' + file.name)
      const path = join(file.parentPath, file.name)
      const key = path.slice(stage.length + 1).split(sep).join('/')
      files[key] = createHash('sha256').update(await readFile(path)).digest('hex')
    }
    for (const key of ['dist/index.html', 'dist/reference.html', 'dist/licenses.json', 'dist' + entry, 'dist' + style,
      'shared/meta.json', 'api/resources/model_inputs.json']) {
      if (!files[key]) throw new Error('Missing resource: ' + key)
    }
    await writeFile(join(stage, 'manifest.json'), JSON.stringify({ format: 1, version, files }))
    const archive = join(work, 'resources.pak')
    createArchive(archive, stage, ['manifest.json', 'dist', 'shared', 'api'])
    await rename(archive, output)
  } finally {
    await rm(work, { recursive: true, force: true })
  }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  await packResources(resolve(process.argv[2]), process.argv[3])
}
