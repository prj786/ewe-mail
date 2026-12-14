# Maintainer: scubba
#
# ewe-mail — your mail: Gmail and any other account, in one inbox. A native
# ewe window on libewe (ewe's toolkit on iced) since 0.2.0-beta: no web view,
# the HTML of a mail drawn by Blitz on the CPU (docs/MAIL-LIBEWE.md). No
# privileged helper: it talks to your mail servers as you. 0.1's Tauri build
# is at the tag `tauri-final`.

pkgname=ewe-mail
# The git TAG and the pacman pkgver are different strings and always will
# be: a tag may carry -beta, an Arch pkgver may not contain a hyphen. Of the
# legal spellings only 0.2.0beta sorts BELOW the eventual 0.2.0 under vercmp.
# The archive is addressed by the TAG and extracts to <repo>-<tag without the
# leading v>, so the source URL and the directory below follow _tag, never
# pkgver. The release workflow rewrites both.
_tag=v0.2.0-beta
pkgver=0.2.0beta
pkgrel=1
pkgdesc="ewe Mail — your mail: Gmail and any other account, in one inbox"
arch=('x86_64' 'aarch64')
url="https://github.com/prj786/ewe-mail"
license=('MIT')

# winit opens Wayland and xkbcommon with dlopen, so they are listed here (as
# ewe Files and ewe Settings list them); fontconfig is linked (Blitz's system
# fonts for a mail's own font names). The ICU data for dates is compiled in.
depends=(
  'wayland'
  'libxkbcommon'
  'fontconfig'
  'python'         # the ewe tools it reads the accounts through are Python
  'libsecret'      # secret-tool: the mail passwords, read from the keyring
  'xdg-utils'      # xdg-open: links and opened attachments
)
# ewe depends on ewe-mail (it is preinstalled, like ewe Sync): a hard
# dependency back is a cycle, so ewe is optional here, as in ewe Sync.
optdepends=(
  'ewe: the accounts (ewe-mail, ewe-auth), the look (ewe-theme) and the Mail plugin'
  'ewe-sync: add, change and remove mail accounts (its Mail and Google pages)'
)
# git: libewe is a git dependency, pinned by rev in Cargo.lock. A C compiler
# (base-devel) builds the bundled SQLite and aws-lc; pkgconf finds fontconfig.
makedepends=('rust' 'cargo' 'git' 'pkgconf')

# Arch's makepkg LTO breaks linking some crates' assembly (aws-lc, ring: a
# wall of undefined symbols); Rust-level fat LTO stays on in Cargo.toml.
options=(!lto !debug)

source=("$pkgname-$pkgver.tar.gz::$url/archive/refs/tags/$_tag.tar.gz")
sha256sums=('SKIP')

build() {
  cd "$srcdir/$pkgname-${_tag#v}"
  # A cold build is Blitz/Stylo-heavy: ~10 min on 8 cores, 20-30 on 4.
  cargo build --release --locked -p ewe-mail-app
}

package() {
  cd "$srcdir/$pkgname-${_tag#v}"

  # the binary is ewe-mail-APP: /usr/bin/ewe-mail is the core's CLI (ewe's)
  install -Dm755 target/release/ewe-mail-app "$pkgdir/usr/bin/ewe-mail-app"

  install -Dm644 packaging/io.github.prj786.ewe-mail.desktop \
    "$pkgdir/usr/share/applications/io.github.prj786.ewe-mail.desktop"
  for s in 32 64 128 256; do
    install -Dm644 "packaging/icons/${s}x${s}.png" \
      "$pkgdir/usr/share/icons/hicolor/${s}x${s}/apps/io.github.prj786.ewe-mail.png"
  done
  install -Dm644 packaging/ewe-mail.svg \
    "$pkgdir/usr/share/icons/hicolor/scalable/apps/io.github.prj786.ewe-mail.svg"

  install -Dm644 LICENSE "$pkgdir/usr/share/licenses/$pkgname/LICENSE"
  # compiled into the binary by libewe: Geist (OFL) and the Lucide-drawn icons
  install -Dm644 packaging/licenses/GEIST-LICENSE "$pkgdir/usr/share/licenses/$pkgname/GEIST-LICENSE"
  install -Dm644 packaging/licenses/LUCIDE-LICENSE "$pkgdir/usr/share/licenses/$pkgname/LUCIDE-LICENSE"
}
