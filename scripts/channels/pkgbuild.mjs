// The Arch package rma-bin, repacked from the release's .deb. See release.mjs
// for the command line.
import { runGenerator } from './release.mjs'

export function pkgbuildFile(release) {
  return `pkgname=rma-bin
pkgver=${release.version}
pkgrel=1
pkgdesc="Console for the coding agents on your computer"
arch=('x86_64')
url="https://github.com/${release.repo}"
license=('Apache-2.0')
depends=('webkit2gtk-4.1' 'gtk3' 'libayatana-appindicator' 'hicolor-icon-theme')
optdepends=(
  'gnome-keyring: keep keys in the system keyring (or any Secret Service provider)'
  'kwallet: keep keys in the system keyring (or any Secret Service provider)'
)
provides=('rma')
conflicts=('rma')
options=('!strip' '!debug')
source=("rma-$pkgver.deb::${release.url('RMA-amd64.deb')}")
sha256sums=('${release.hash('RMA-amd64.deb')}')

package() {
  bsdtar -xf "$srcdir"/data.tar.* -C "$pkgdir"
}
`
}

runGenerator(import.meta.url, (release) => ({ 'rma-bin/PKGBUILD': pkgbuildFile(release) }))
