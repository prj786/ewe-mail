# Maintainer: scubba
#
# ewe-mail — your mail: Gmail and any other account, in one inbox. An ewe
# window over your mail servers. Tauri v2 has no pacman bundler, so this
# PKGBUILD is how it is packaged for Arch, exactly like ewe Sync, Komble and
# ewe Settings. No privileged helper: it talks to your mail servers as you.

pkgname=ewe-mail
# The git TAG and the pacman pkgver are different strings and always will
# be: a tag may carry -beta, an Arch pkgver may not contain a hyphen. Of the
# legal spellings only 0.1.0beta sorts BELOW the eventual 0.1.0 under vercmp.
# The archive is addressed by the TAG and extracts to <repo>-<tag without the
# leading v>, so the source URL and the directory below follow _tag, never
# pkgver. The release workflow rewrites both.
_tag=v0.1.0-beta
pkgver=0.1.0beta
pkgrel=1
pkgdesc="ewe Mail — your mail: Gmail and any other account, in one inbox"
arch=('x86_64' 'aarch64')
url="https://github.com/prj786/ewe-mail"
license=('MIT')

depends=(
  'webkit2gtk-4.1'
  'gtk3'
  'python'         # the ewe tools it reads the accounts through are Python
  'libsecret'      # secret-tool: the mail passwords, read from the keyring
  'xdg-utils'      # xdg-open: links and opened attachments
)
# ewe depends on ewe-mail (it is preinstalled, like ewe Sync): a hard
# dependency back would be a cycle, so ewe is optional here, as in ewe Sync.
optdepends=(
  'ewe: the accounts (ewe-mail, ewe-auth), the look (ewe-theme) and the Mail plugin'
  'ewe-sync: add, change and remove mail accounts (its Mail and Google pages)'
)
makedepends=('rust' 'cargo' 'nodejs' 'npm')

# Arch's makepkg LTO breaks linking some crates' assembly (see Komble's
# PKGBUILD for the full story); Rust-level LTO stays on in Cargo.toml.
options=(!lto !debug)

source=("$pkgname-$pkgver.tar.gz::$url/archive/refs/tags/$_tag.tar.gz")
sha256sums=('SKIP')

build() {
  cd "$srcdir/$pkgname-${_tag#v}"
  npm ci
  # Through the Tauri CLI, never bare `cargo build`: tauri-build decides
  # dev-vs-production at compile time and a plain cargo build bakes the vite
  # devUrl into the binary. --no-bundle: this PKGBUILD is the packaging.
  npm run tauri build -- --no-bundle
}

package() {
  cd "$srcdir/$pkgname-${_tag#v}"

  # the binary is ewe-mail-APP: /usr/bin/ewe-mail is the core's CLI
  install -Dm755 src-tauri/target/release/ewe-mail-app "$pkgdir/usr/bin/ewe-mail-app"

  install -Dm644 packaging/io.github.prj786.ewe-mail.desktop \
    "$pkgdir/usr/share/applications/io.github.prj786.ewe-mail.desktop"
  for s in 32 64 128 256; do
    install -Dm644 "src-tauri/icons/${s}x${s}.png" \
      "$pkgdir/usr/share/icons/hicolor/${s}x${s}/apps/io.github.prj786.ewe-mail.png"
  done
  install -Dm644 packaging/ewe-mail.svg \
    "$pkgdir/usr/share/icons/hicolor/scalable/apps/io.github.prj786.ewe-mail.svg"

  install -Dm644 LICENSE "$pkgdir/usr/share/licenses/$pkgname/LICENSE"
  # the bundled faces (compiled into the binary's frontend): Geist is OFL
  install -Dm644 src/assets/GEIST-LICENSE "$pkgdir/usr/share/licenses/$pkgname/GEIST-LICENSE"
  install -Dm644 src/assets/LUCIDE-LICENSE "$pkgdir/usr/share/licenses/$pkgname/LUCIDE-LICENSE"
}
