// The winget manifest moreweb.RMA: the setup program installs for one user,
// the MSI for the whole machine. See release.mjs for the command line.
import { runGenerator } from './release.mjs'

const ID = 'moreweb.RMA'
const SCHEMA = '1.6.0'
// bundle.windows.wix.upgradeCode in src-tauri/tauri.conf.json.
const UPGRADE_CODE = '{B46A903A-CE8D-5B43-85A7-BD2E34F9697E}'

function manifest(release, type, body) {
  return [
    `PackageIdentifier: ${ID}`,
    `PackageVersion: ${release.version}`,
    ...body,
    `ManifestType: ${type}`,
    `ManifestVersion: ${SCHEMA}`,
    '',
  ].join('\n')
}

export function wingetFiles(release) {
  const sha = (name) => release.hash(name).toUpperCase()
  return {
    [`${ID}.yaml`]: manifest(release, 'version', ['DefaultLocale: en-US']),
    [`${ID}.installer.yaml`]: manifest(release, 'installer', [
      'Installers:',
      '- Architecture: x64',
      '  InstallerType: nullsoft',
      '  Scope: user',
      `  InstallerUrl: ${release.url('RMA-Setup-x64.exe')}`,
      `  InstallerSha256: ${sha('RMA-Setup-x64.exe')}`,
      '- Architecture: x64',
      '  InstallerType: wix',
      '  Scope: machine',
      `  InstallerUrl: ${release.url('RMA-Setup-x64.msi')}`,
      `  InstallerSha256: ${sha('RMA-Setup-x64.msi')}`,
      '  AppsAndFeaturesEntries:',
      `  - UpgradeCode: '${UPGRADE_CODE}'`,
    ]),
    [`${ID}.locale.en-US.yaml`]: manifest(release, 'defaultLocale', [
      'PackageLocale: en-US',
      'Publisher: moreweb',
      'PackageName: RMA',
      `PackageUrl: https://github.com/${release.repo}`,
      'License: Apache-2.0',
      `LicenseUrl: https://github.com/${release.repo}/blob/main/LICENSE`,
      'ShortDescription: A console for the coding agents on your computer',
      `ReleaseNotesUrl: https://github.com/${release.repo}/releases/tag/${release.tag}`,
    ]),
  }
}

runGenerator(import.meta.url, (release) =>
  Object.fromEntries(Object.entries(wingetFiles(release)).map(([name, text]) => [`winget/${name}`, text])),
)
