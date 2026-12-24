#!/usr/bin/env python3
"""Generate canonical release.json v2 using Python stdlib only.

Reads release metadata from environment variables (or positional fallback avoided for clarity):
  TAG, VERSION, PRERELEASE, PUB_DATE, BASE_URL, SERVER_DIGEST, OUT_PATH (default: release.json)
"""

import hashlib
import json
import os
import sys

IGNORED = {"release.json", "SHA256SUMS.txt", "SHA256SUMS.txt.sig", "SHA256SUMS.txt.sshsig"}


def classify(name: str):
    low = name.lower()
    if name.startswith("telpora-server-linux-"):
        return ("server", "linux", "arm64" if "arm64" in low else "amd64", "tar.gz")
    if name.startswith("telpora-darwin-"):
        return ("cli", "darwin", "arm64" if "arm64" in low else "amd64", "tar.gz")
    if name.startswith("telpora-linux-"):
        return ("cli", "linux", "arm64" if "arm64" in low else "amd64", "tar.gz")
    if name.startswith("telpora-windows-"):
        return ("cli", "windows", "amd64", "zip")
    if low.endswith(".dmg"):
        return ("desktop", "darwin", "arm64" if "aarch64" in low or "arm64" in low else "amd64", "dmg")
    if low.endswith(".deb"):
        return ("desktop", "linux", "arm64" if "arm64" in low or "aarch64" in low else "amd64", "deb")
    if low.endswith(".rpm"):
        return ("desktop", "linux", "arm64" if "aarch64" in low or "arm64" in low else "amd64", "rpm")
    if low.endswith(".appimage"):
        return ("desktop", "linux", "arm64" if "aarch64" in low or "arm64" in low else "amd64", "appimage")
    if low.endswith("-setup.exe"):
        return ("desktop", "windows", "amd64", "exe")
    return ("meta", None, None, None)


def main() -> int:
    tag = os.environ["TAG"]
    version = os.environ["VERSION"]
    prerelease = os.environ.get("PRERELEASE", "false").lower() == "true"
    pub_date = os.environ["PUB_DATE"]
    base_url = os.environ["BASE_URL"].rstrip("/")
    server_digest = os.environ.get("SERVER_DIGEST", "").strip()
    out_path = os.environ.get("OUT_PATH", "release.json")
    asset_dir = os.environ.get("ASSET_DIR", ".")

    assets = []
    for name in sorted(os.listdir(asset_dir)):
        full = os.path.join(asset_dir, name)
        if not os.path.isfile(full) or name in IGNORED:
            continue
        with open(full, "rb") as fh:
            data = fh.read()
        kind, os_name, arch, fmt = classify(name)
        assets.append(
            {
                "name": name,
                "url": f"{base_url}/{name}",
                "sha256": hashlib.sha256(data).hexdigest(),
                "size": len(data),
                "kind": kind,
                "os": os_name,
                "arch": arch,
                "format": fmt,
            }
        )

    manifest = {
        "schema_version": 2,
        "tag_name": tag,
        "version": version,
        "prerelease": prerelease,
        "published_at": pub_date,
        "server_image": f"ghcr.io/telpora/server:{tag}",
        "server_image_digest": server_digest or None,
        "assets": assets,
    }
    with open(out_path, "w", encoding="utf-8") as fh:
        json.dump(manifest, fh, indent=2)
        fh.write("\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
