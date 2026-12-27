#!/bin/sh
# Type-checks the macOS build of the whole workspace from Linux (no Mac, no Xcode).
#
#   DOCS_RS=1 lets the Apple-framework crates skip build steps that need the
#   macOS SDK. The one remaining C build is SQLite (rusqlite's `bundled`
#   feature in postgrad-core), which a Linux `cc` cannot compile for macOS; a
#   stand-in compiler that writes empty object files gets past it. Nothing is
#   linked or run: this proves the Rust type-checks, not that it works.
set -eu
cd "$(dirname "$0")/.."
stub="$(mktemp -d)/cc-stub"
cat > "$stub" <<'STUB'
#!/bin/sh
if [ "$1" = "-E" ]; then exec cc "$@"; fi   # compiler-family probe
if [ "$1" = "-?" ]; then exit 1; fi
out=""
while [ $# -gt 0 ]; do
  if [ "$1" = "-o" ]; then out="$2"; shift; fi
  shift
done
[ -n "$out" ] && : > "$out"
exit 0
STUB
chmod +x "$stub"
target="${1:-aarch64-apple-darwin}"
DOCS_RS=1 CC_aarch64_apple_darwin="$stub" CC_x86_64_apple_darwin="$stub" \
  cargo check --workspace --all-targets --target "$target"
