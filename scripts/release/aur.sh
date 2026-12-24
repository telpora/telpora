#!/usr/bin/env bash
set -euo pipefail

# Updates AUR packages (telpora-cli-bin and telpora-bin).
# Reads AUR_KEY strictly from environment variable.

TAG="${TAG:?TAG is required}"
VERSION="${VERSION:?VERSION is required}"
REPO="${REPO:?REPO is required}"
AUR_KEY="${AUR_KEY:?AUR_KEY is required}"
SUMS_FILE="${SUMS_FILE:-/tmp/aur-assets/SHA256SUMS.txt}"

PKGVER="${VERSION//-/.}"
SHA_CLI_X64="$(grep 'telpora-linux-amd64.tar.gz' "${SUMS_FILE}" | awk '{print $1}')"
SHA_CLI_ARM64="$(grep 'telpora-linux-arm64.tar.gz' "${SUMS_FILE}" | awk '{print $1}')"
SHA_DEB_X64="$(grep "Telpora_${VERSION}_amd64.deb" "${SUMS_FILE}" | awk '{print $1}')"
SHA_DEB_ARM64="$(grep "Telpora_${VERSION}_arm64.deb" "${SUMS_FILE}" | awk '{print $1}')"

mkdir -p ~/.ssh
printf '%s\n' "${AUR_KEY}" > ~/.ssh/aur_id
chmod 600 ~/.ssh/aur_id
ssh-keyscan -H aur.archlinux.org >> ~/.ssh/known_hosts 2>/dev/null
export GIT_SSH_COMMAND="ssh -i ~/.ssh/aur_id -o IdentitiesOnly=yes"

# 1. telpora-cli-bin
rm -rf /tmp/aur-cli
git clone ssh://aur@aur.archlinux.org/telpora-cli-bin.git /tmp/aur-cli
cat > /tmp/aur-cli/PKGBUILD <<EOF
pkgname=telpora-cli-bin
pkgver=${PKGVER}
pkgrel=1
pkgdesc='Fast, open-source localhost tunnel, webhook inspector, and MCP CLI'
arch=('x86_64' 'aarch64')
url='https://telpora.com'
license=('AGPL-3.0-only')
provides=('telpora')
conflicts=('telpora' 'telpora-cli')
source_x86_64=("telpora-\${pkgver}-x86_64.tar.gz::https://github.com/${REPO}/releases/download/${TAG}/telpora-linux-amd64.tar.gz")
source_aarch64=("telpora-\${pkgver}-aarch64.tar.gz::https://github.com/${REPO}/releases/download/${TAG}/telpora-linux-arm64.tar.gz")
sha256sums_x86_64=('${SHA_CLI_X64}')
sha256sums_aarch64=('${SHA_CLI_ARM64}')

package() {
  install -Dm755 "\${srcdir}/telpora" "\${pkgdir}/usr/bin/telpora"
}
EOF
cat > /tmp/aur-cli/.SRCINFO <<EOF
pkgbase = telpora-cli-bin
	pkgdesc = Fast, open-source localhost tunnel, webhook inspector, and MCP CLI
	pkgver = ${PKGVER}
	pkgrel = 1
	url = https://telpora.com
	arch = x86_64
	arch = aarch64
	license = AGPL-3.0-only
	provides = telpora
	conflicts = telpora
	conflicts = telpora-cli
	source_x86_64 = telpora-${PKGVER}-x86_64.tar.gz::https://github.com/${REPO}/releases/download/${TAG}/telpora-linux-amd64.tar.gz
	sha256sums_x86_64 = ${SHA_CLI_X64}
	source_aarch64 = telpora-${PKGVER}-aarch64.tar.gz::https://github.com/${REPO}/releases/download/${TAG}/telpora-linux-arm64.tar.gz
	sha256sums_aarch64 = ${SHA_CLI_ARM64}

pkgname = telpora-cli-bin
EOF
cd /tmp/aur-cli
git config user.name "telpora-release-bot"
git config user.email "release@telpora.com"
git add PKGBUILD .SRCINFO
if ! git diff --cached --quiet; then
  git commit -m "chore: release ${PKGVER}"
  git push origin HEAD:master
fi

# 2. telpora-bin (Desktop)
rm -rf /tmp/aur-desktop
git clone ssh://aur@aur.archlinux.org/telpora-bin.git /tmp/aur-desktop
cat > /tmp/aur-desktop/PKGBUILD <<EOF
pkgname=telpora-bin
pkgver=${PKGVER}
pkgrel=1
pkgdesc='Native desktop workbench for localhost tunnels, request inspection, and stacks'
arch=('x86_64' 'aarch64')
url='https://telpora.com'
license=('AGPL-3.0-only')
depends=('webkit2gtk-4.1' 'gtk3' 'libayatana-appindicator')
provides=('telpora-desktop')
conflicts=('telpora-desktop')
source_x86_64=("telpora-\${pkgver}-amd64.deb::https://github.com/${REPO}/releases/download/${TAG}/Telpora_${VERSION}_amd64.deb")
source_aarch64=("telpora-\${pkgver}-arm64.deb::https://github.com/${REPO}/releases/download/${TAG}/Telpora_${VERSION}_arm64.deb")
sha256sums_x86_64=('${SHA_DEB_X64}')
sha256sums_aarch64=('${SHA_DEB_ARM64}')

package() {
  bsdtar -xf "\${srcdir}/data.tar."* -C "\${pkgdir}"
}
EOF
cat > /tmp/aur-desktop/.SRCINFO <<EOF
pkgbase = telpora-bin
	pkgdesc = Native desktop workbench for localhost tunnels, request inspection, and stacks
	pkgver = ${PKGVER}
	pkgrel = 1
	url = https://telpora.com
	arch = x86_64
	arch = aarch64
	license = AGPL-3.0-only
	depends = webkit2gtk-4.1
	depends = gtk3
	depends = libayatana-appindicator
	provides = telpora-desktop
	conflicts = telpora-desktop
	source_x86_64 = telpora-${PKGVER}-amd64.deb::https://github.com/${REPO}/releases/download/${TAG}/Telpora_${VERSION}_amd64.deb
	sha256sums_x86_64 = ${SHA_DEB_X64}
	source_aarch64 = telpora-${PKGVER}-arm64.deb::https://github.com/${REPO}/releases/download/${TAG}/Telpora_${VERSION}_arm64.deb
	sha256sums_aarch64 = ${SHA_DEB_ARM64}

pkgname = telpora-bin
EOF
cd /tmp/aur-desktop
git config user.name "telpora-release-bot"
git config user.email "release@telpora.com"
git add PKGBUILD .SRCINFO
if ! git diff --cached --quiet; then
  git commit -m "chore: release ${PKGVER}"
  git push origin HEAD:master
fi
