import { execFileSync } from 'node:child_process'
import { defineConfig } from 'vite'
import { svelte } from '@sveltejs/vite-plugin-svelte'
import { version } from './package.json'

function buildInfo() {
  let commit: string | null = null
  try {
    const git = (...args: string[]) =>
      execFileSync('git', args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).trim()
    const head = git('rev-parse', '--short=12', 'HEAD')
    commit = head + (git('status', '--porcelain', '--untracked-files=normal') ? '-dirty' : '')
  } catch {
    // Source archives can be built without Git metadata.
  }
  const epoch = process.env.SOURCE_DATE_EPOCH
  const date = new Date(epoch ? Number(epoch) * 1000 : Date.now()).toISOString()
  return { version, date, commit }
}

const id = 'virtual:build-info'
export default defineConfig({
  plugins: [
    svelte(),
    {
      name: 'vortallum-build-info',
      resolveId(source) {
        if (source === id) return '\0' + id
      },
      load(source) {
        if (source === '\0' + id) return 'export const buildInfo = ' + JSON.stringify(buildInfo())
      },
    },
  ],
  clearScreen: false,
  build: { target: 'safari15', rollupOptions: { output: { manualChunks: { markdown: ['markdown-it'] } } } },
})
