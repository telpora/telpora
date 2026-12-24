#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

FAIL=0

# 1. Zero-internal-files-in-git guard (checks both tracked and staged files)
FORBIDDEN_REGEX='(^|/)(\.agents|AGENTS\.md|CLAUDE\.md|SKILL\.md|skills|skills-lock\.json|\.internal|\.local|\.idea|\.vscode|\.DS_Store)(\/|$)|^\.cargo/config(\.toml)?$|(^|/)\.env(\.[^/]+)?$|\.(pem|key)$'

GIT_FILES="$(
  {
    git ls-files
    git diff --cached --name-only --diff-filter=ACMR
  } | sort -u
)"

while IFS= read -r file; do
  [[ -z "$file" ]] && continue
  # Allow .env.example explicitly
  if [[ "$file" == *.env.example ]]; then
    continue
  fi
  if [[ "$file" =~ $FORBIDDEN_REGEX ]]; then
    echo "FAIL [git-hygiene]: forbidden internal/secret file tracked or staged: $file"
    FAIL=1
  fi
done <<< "$GIT_FILES"

# 2. Ensure no orphan apps/edge binary exists in public repo
if [[ -d "$ROOT/apps/edge" ]]; then
  echo "FAIL [layout]: orphan apps/edge directory is not allowed in public repo (use crates/edge)"
  FAIL=1
fi

# 3. Strict lowercase filename audit (excluding tool-mandated exceptions)
ALLOWED_UPPER='^(Cargo\.toml|Cargo\.lock|LICENSE\.md|NOTICE|README\.md|SECURITY\.md|CONTRIBUTING\.md|CODEOWNERS|Dockerfile|Makefile|Caddyfile)$'

while IFS= read -r path; do
  [[ -z "$path" ]] && continue
  # Allow GitHub-mandated .github/ISSUE_TEMPLATE/ directory
  if [[ "$path" =~ ^\.github/ISSUE_TEMPLATE/ ]]; then
    continue
  fi
  base="$(basename "$path")"
  if [[ "$base" =~ [A-Z] ]] && ! [[ "$base" =~ $ALLOWED_UPPER ]]; then
    echo "FAIL [naming]: uppercase characters in filename: $path"
    FAIL=1
  fi
done < <(git ls-files --cached --others --exclude-standard)

# 4. Base UI + Phosphor Icons only (zero @radix-ui, zero competing icon packs)
if grep -rn --exclude-dir=node_modules --exclude-dir=target --exclude-dir=.git --exclude-dir=dist '@radix-ui' packages apps 2>/dev/null; then
  echo "FAIL [ui]: @radix-ui reference detected; use @base-ui/react only"
  FAIL=1
fi

if grep -rnE --exclude-dir=node_modules --exclude-dir=target --exclude-dir=.git --exclude-dir=dist '(lucide-react|@tabler/icons-react|@hugeicons/react)' packages apps 2>/dev/null; then
  echo "FAIL [ui]: disallowed icon library detected; use @phosphor-icons/react only"
  FAIL=1
fi

# 5. @telpora/ui must stay 100% framework-agnostic (no @inertiajs/react coupling)
if grep -rn --exclude-dir=node_modules --exclude-dir=dist '@inertiajs/react' packages/ui 2>/dev/null; then
  echo "FAIL [ui]: @inertiajs/react detected inside packages/ui; keep @telpora/ui framework-agnostic"
  FAIL=1
fi

# 6. Feature pages in apps/ must consume @telpora/ui wrappers, not raw @base-ui/react directly
if grep -rn --exclude-dir=node_modules --exclude-dir=target --exclude-dir=dist '@base-ui/react' apps 2>/dev/null; then
  echo "FAIL [ui]: direct @base-ui/react import in apps/; import ergonomic wrappers from @telpora/ui instead"
  FAIL=1
fi

if [[ "$FAIL" -ne 0 ]]; then
  exit 1
fi

echo "OK: all selfhosted repository checks passed."
