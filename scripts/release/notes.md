## Telpora __TAG__

### Quick Install
**CLI (macOS & Linux):**
```bash
curl -fsSL https://get.telpora.com | sh
```
**CLI (Windows PowerShell):**
```powershell
irm https://get.telpora.com | iex
```
**Homebrew (Recommended on macOS):**
```bash
brew install telpora/tap/telpora
brew install --cask telpora/tap/telpora
```
**Linux Desktop (Debian / Ubuntu / Linux Mint):**
```bash
sudo apt install ./Telpora_*.deb
```
**Self-Hosted Server (Docker):**
```bash
docker pull ghcr.io/telpora/server:__TAG__
```

> **macOS Direct Download Note (Ad-Hoc Signed):**
> If you download the `.dmg` directly instead of using Homebrew Cask, drag `Telpora.app` to `/Applications` and run once:
> ```bash
> xattr -cr /Applications/Telpora.app
> ```
