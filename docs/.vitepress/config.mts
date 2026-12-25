// The user guide website. VitePress builds the pages in docs/user/.
// `just docs` serves it while you edit. The Docs workflow publishes it.
import { readdirSync, readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { defineConfig, type DefaultTheme, type Plugin } from 'vitepress'

const repo = 'https://github.com/EdenEast/stenna'

// Every page in docs/user/, in reading order. The home page is not listed.
const guide: DefaultTheme.SidebarItem[] = [
  { text: 'Install Stenna', link: '/install' },
  { text: 'Record and review meetings', link: '/meetings' },
  { text: 'Meeting notes', link: '/meeting-notes' },
  { text: 'Dictation', link: '/dictation' },
  { text: 'Providers', link: '/providers' },
  { text: 'Shortcuts', link: '/shortcuts' },
  { text: 'Appearance and reading', link: '/appearance' },
  { text: 'Models', link: '/models' },
  { text: 'Privacy and your data', link: '/privacy-and-data' },
]

// A page missing from the sidebar could only be found through search, so
// fail the build instead.
const srcDir = fileURLToPath(new URL('../user/', import.meta.url))
const unlisted = readdirSync(srcDir)
  .filter((file) => file.endsWith('.md') && file !== 'index.md')
  .map((file) => `/${file.slice(0, -'.md'.length)}`)
  .filter((link) => !guide.some((item) => item.link === link))
if (unlisted.length > 0) {
  throw new Error(`Add these pages to the sidebar in docs/.vitepress/config.mts: ${unlisted.join(', ')}`)
}

// The app's icon, served as /icon.svg from where the app keeps it, so the
// site never holds a copy that falls out of date.
const iconFile = fileURLToPath(new URL('../../crates/stenna/src-tauri/icons/icon.svg', import.meta.url))
function appIcon(): Plugin {
  return {
    name: 'stenna-app-icon',
    configureServer(server) {
      server.middlewares.use((req, res, next) => {
        if (req.url?.split('?')[0].endsWith('/icon.svg')) {
          res.setHeader('Content-Type', 'image/svg+xml')
          res.end(readFileSync(iconFile))
        } else {
          next()
        }
      })
    },
    generateBundle() {
      this.emitFile({ type: 'asset', fileName: 'icon.svg', source: readFileSync(iconFile) })
    },
  }
}

export default defineConfig({
  title: 'Stenna',
  description: 'Record your meetings, get the notes, and dictate into any app. Speech recognition runs on your own computer.',
  lang: 'en',
  srcDir: 'user',
  outDir: '../target/docs',
  // Published at https://edeneast.github.io/stenna/.
  base: '/stenna/',
  cleanUrls: true,
  head: [['link', { rel: 'icon', type: 'image/svg+xml', href: '/stenna/icon.svg' }]],
  vite: { plugins: [appIcon()] },
  themeConfig: {
    logo: '/icon.svg',
    nav: [
      { text: 'Guide', link: '/install', activeMatch: '^/(?!$)' },
      { text: 'Releases', link: `${repo}/releases` },
    ],
    sidebar: [{ text: 'User guide', items: guide }],
    outline: { level: [2, 3], label: 'On this page' },
    search: { provider: 'local' },
    socialLinks: [{ icon: 'github', link: repo }],
    editLink: {
      pattern: `${repo}/edit/main/docs/user/:path`,
      text: 'Suggest a change to this page',
    },
    docFooter: { prev: 'Previous', next: 'Next' },
  },
})
