#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
IMAGES="$ROOT/images"

echo "Building NixOS (i686) 9pfs image via Nix..."
OUT="$(nix build --no-link --print-out-paths "$ROOT#nixos-image")"

mkdir -p "$IMAGES"
rm -rf "$IMAGES/nixos" "$IMAGES/nixos-fs.json"
cp "$OUT/nixos-fs.json" "$IMAGES/nixos-fs.json"
cp -r "$OUT/nixos" "$IMAGES/nixos"
chmod -R u+w "$IMAGES/nixos" "$IMAGES/nixos-fs.json"

echo "Done! Installed NixOS image into:"
echo "  $IMAGES/nixos-fs.json"
echo "  $IMAGES/nixos/"
