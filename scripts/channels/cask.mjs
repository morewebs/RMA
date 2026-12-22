// The Homebrew cask Casks/rma.rb. The app updates itself, so brew leaves an
// installed copy alone. See release.mjs for the command line.
import { readFileSync } from 'node:fs'

import { runGenerator } from './release.mjs'

const IDENTIFIER = 'space.moreweb.openremote'
const MACOS = { 11: 'big_sur', 12: 'monterey', 13: 'ventura', 14: 'sonoma', 15: 'sequoia' }

export function caskFile(release, { minimumSystemVersion }) {
  const macos = MACOS[Number.parseInt(minimumSystemVersion, 10)]
  if (!macos) throw new Error(`no Homebrew name for macOS ${minimumSystemVersion}`)
  // `zap` runs only when someone asks for it, and then takes the data folder
  // (~/.openremote, with its chats) along with the app's own files.
  return `cask "rma" do
  version "${release.version}"
  sha256 "${release.hash('RMA-universal.dmg')}"

  url "https://github.com/${release.repo}/releases/download/v#{version}/RMA-universal.dmg"
  name "RMA"
  desc "Console for the coding agents on your computer"
  homepage "https://github.com/${release.repo}"

  livecheck do
    url :url
    regex(/^v(\\d+(?:\\.\\d+)+)$/i)
    strategy :github_releases
  end

  auto_updates true
  depends_on macos: :${macos}

  app "RMA.app"

  uninstall quit: "${IDENTIFIER}"

  zap trash: [
    "~/.openremote",
    "~/Library/Application Support/${IDENTIFIER}",
    "~/Library/Caches/${IDENTIFIER}",
    "~/Library/Logs/${IDENTIFIER}",
    "~/Library/Preferences/${IDENTIFIER}.plist",
    "~/Library/WebKit/${IDENTIFIER}",
  ]
end
`
}

runGenerator(import.meta.url, (release) => {
  const config = JSON.parse(readFileSync(new URL('../../src-tauri/tauri.macos.conf.json', import.meta.url), 'utf8'))
  return { 'Casks/rma.rb': caskFile(release, config.bundle.macOS) }
})
