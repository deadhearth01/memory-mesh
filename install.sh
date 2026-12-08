#!/usr/bin/env sh
# MemoryMesh installer — macOS & Linux
#   curl -fsSL https://raw.githubusercontent.com/deadhearth01/memory-mesh/main/install.sh | sh
# Set MEMORYMESH_NO_SETUP=1 to skip auto-connecting your coding agents.
set -e
REPO="${MEMORYMESH_REPO:-https://github.com/deadhearth01/memory-mesh}"

if ! command -v cargo >/dev/null 2>&1; then
  [ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
fi
if ! command -v cargo >/dev/null 2>&1; then
  echo "→ Rust toolchain not found; installing rustup (https://rustup.rs)…"
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
  . "$HOME/.cargo/env"
fi

DIR="$(cd "$(dirname "$0")" 2>/dev/null && pwd || echo "")"
if [ -n "$DIR" ] && [ -f "$DIR/Cargo.toml" ] && grep -q 'name = "memorymesh"' "$DIR/Cargo.toml"; then
  echo "→ building MemoryMesh from $DIR"
  cargo install --path "$DIR" --force --locked
else
  echo "→ installing MemoryMesh from $REPO"
  cargo install --git "$REPO" --force --locked
fi

echo "✔ installed: $(command -v memorymesh || echo "$HOME/.cargo/bin/memorymesh")"
if [ -z "$MEMORYMESH_NO_SETUP" ]; then
  "$HOME/.cargo/bin/memorymesh" setup || true
fi
echo
echo "Try it:   memorymesh demo --fresh   &&   memorymesh serve --open"
