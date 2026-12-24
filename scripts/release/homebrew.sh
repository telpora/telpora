#!/usr/bin/env bash
set -euo pipefail

# Renders Formula/telpora.rb and Casks/telpora.rb from SHA256SUMS.txt.
# Set RENDER_ONLY_DIR=<dir> to render templates without cloning/pushing the tap (used in local verification).
# Reads secrets strictly from environment variables (TAP_TOKEN).

TAG="${TAG:?TAG is required}"
VERSION="${VERSION:?VERSION is required}"
HAS_APPLE_CERT="${HAS_APPLE_CERT:-false}"
ASSET_DIR="${ASSET_DIR:-/tmp/release-assets}"
SUMS_FILE="${ASSET_DIR}/SHA256SUMS.txt"

cd "${ASSET_DIR}"
SHA_DARWIN_ARM64="$(grep 'telpora-darwin-arm64.tar.gz' "${SUMS_FILE}" | awk '{print $1}')"
SHA_DARWIN_AMD64="$(grep 'telpora-darwin-amd64.tar.gz' "${SUMS_FILE}" | awk '{print $1}')"
SHA_LINUX_AMD64="$(grep 'telpora-linux-amd64.tar.gz' "${SUMS_FILE}" | awk '{print $1}')"
SHA_LINUX_ARM64="$(grep 'telpora-linux-arm64.tar.gz' "${SUMS_FILE}" | awk '{print $1}')"
DMG_ARM64="$(ls *aarch64*.dmg 2>/dev/null | head -n 1 || true)"
DMG_AMD64="$(ls *x64*.dmg 2>/dev/null | head -n 1 || true)"

if [ -z "${DMG_ARM64}" ] || [ -z "${DMG_AMD64}" ]; then
  echo "ERROR: Missing macOS DMG artifact(s): arm64='${DMG_ARM64}' x64='${DMG_AMD64}'" >&2
  exit 1
fi

SHA_DMG_ARM64="$(grep "${DMG_ARM64}" "${SUMS_FILE}" | awk '{print $1}')"
SHA_DMG_AMD64="$(grep "${DMG_AMD64}" "${SUMS_FILE}" | awk '{print $1}')"

if [ -n "${RENDER_ONLY_DIR:-}" ]; then
  TAP_DIR="${RENDER_ONLY_DIR}"
else
  if [ -z "${TAP_TOKEN:-}" ]; then
    echo "HOMEBREW_TAP_TOKEN not configured — skipping Homebrew tap update."
    exit 0
  fi
  TAP_DIR="/tmp/tap"
  rm -rf "${TAP_DIR}"
  git clone "https://x-access-token:${TAP_TOKEN}@github.com/telpora/homebrew-tap.git" "${TAP_DIR}"
fi

mkdir -p "${TAP_DIR}/Formula" "${TAP_DIR}/Casks"

cat > "${TAP_DIR}/Formula/telpora.rb" <<EOF
class Telpora < Formula
  desc "Secure localhost tunnels, request inspector, and multi-stack workbench"
  homepage "https://telpora.com"
  version "${VERSION}"
  license "AGPL-3.0-only"

  on_macos do
    if Hardware::CPU.arm?
      url "https://github.com/telpora/telpora/releases/download/${TAG}/telpora-darwin-arm64.tar.gz"
      sha256 "${SHA_DARWIN_ARM64}"
    else
      url "https://github.com/telpora/telpora/releases/download/${TAG}/telpora-darwin-amd64.tar.gz"
      sha256 "${SHA_DARWIN_AMD64}"
    end
  end

  on_linux do
    if Hardware::CPU.arm?
      url "https://github.com/telpora/telpora/releases/download/${TAG}/telpora-linux-arm64.tar.gz"
      sha256 "${SHA_LINUX_ARM64}"
    else
      url "https://github.com/telpora/telpora/releases/download/${TAG}/telpora-linux-amd64.tar.gz"
      sha256 "${SHA_LINUX_AMD64}"
    end
  end

  def install
    bin.install "telpora"
    bin.install_symlink "telpora" => "tp" unless (bin/"tp").exist?
    generate_completions_from_executable(bin/"telpora", "completion")
  end

  test do
    system "#{bin}/telpora", "--version"
    system "#{bin}/tp", "--version" if (bin/"tp").exist?
  end
end
EOF

POSTFLIGHT_BLOCK=""
if [ "${HAS_APPLE_CERT}" != "true" ]; then
  POSTFLIGHT_BLOCK=$'\n  postflight do\n    system_command "/usr/bin/xattr",\n                   args: ["-dr", "com.apple.quarantine", "#{appdir}/Telpora.app"],\n                   sudo: false\n  end\n'
fi

cat > "${TAP_DIR}/Casks/telpora.rb" <<EOF
cask "telpora" do
  version "${VERSION}"

  on_arm do
    sha256 "${SHA_DMG_ARM64}"
    url "https://github.com/telpora/telpora/releases/download/${TAG}/${DMG_ARM64}"
  end
  on_intel do
    sha256 "${SHA_DMG_AMD64}"
    url "https://github.com/telpora/telpora/releases/download/${TAG}/${DMG_AMD64}"
  end

  name "Telpora"
  desc "Native desktop workbench for localhost tunnels, request inspection, and stacks"
  homepage "https://telpora.com"

  app "Telpora.app"
${POSTFLIGHT_BLOCK}
  zap trash: [
    "~/Library/Application Support/com.telpora.desktop",
    "~/Library/Caches/com.telpora.desktop",
    "~/Library/Preferences/com.telpora.desktop.plist",
  ]
end
EOF

if [ -n "${RENDER_ONLY_DIR:-}" ]; then
  exit 0
fi

cd "${TAP_DIR}"
git config user.name "telpora-release-bot"
git config user.email "release@telpora.com"
git add Formula/telpora.rb Casks/telpora.rb
if ! git diff --cached --quiet; then
  git commit -m "chore: release telpora ${TAG}"
  git push origin HEAD
fi
