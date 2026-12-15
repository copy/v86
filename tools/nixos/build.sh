#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
IMAGES="$ROOT/images"
FORCE_CONTAINER=0

if [ "${1:-}" = "--docker" ] || [ "${1:-}" = "--container" ]; then
    FORCE_CONTAINER=1
elif [ "${1:-}" = "-h" ] || [ "${1:-}" = "--help" ]; then
    echo "Usage: $0 [--docker]"
    echo "Builds the NixOS (i686) 9pfs image into images/nixos/ and images/nixos-fs.json."
    echo "Uses native Nix if installed; otherwise falls back to Docker/Podman (nixos/nix)."
    exit 0
fi

mkdir -p "$IMAGES"

if [ "$FORCE_CONTAINER" -eq 0 ] && command -v nix >/dev/null 2>&1; then
    echo "Building NixOS (i686) 9pfs image via native Nix..."
    OUT="$(nix --extra-experimental-features "nix-command flakes" build --no-link --print-out-paths "$ROOT#nixos-image")"

    rm -rf "$IMAGES/nixos" "$IMAGES/nixos-fs.json"
    cp "$OUT/nixos-fs.json" "$IMAGES/nixos-fs.json"
    cp -r "$OUT/nixos" "$IMAGES/nixos"
    chmod -R u+w "$IMAGES/nixos" "$IMAGES/nixos-fs.json"
else
    CONTAINER_BIN=""
    if command -v docker >/dev/null 2>&1; then
        CONTAINER_BIN="docker"
    elif command -v podman >/dev/null 2>&1; then
        CONTAINER_BIN="podman"
    else
        echo "Error: neither 'nix', 'docker', nor 'podman' was found in PATH." >&2
        echo "Install Nix (https://nixos.org/download/) or Docker/Podman to build the NixOS image." >&2
        exit 1
    fi

    echo "Nix not found (or --docker requested); building NixOS (i686) 9pfs image via $CONTAINER_BIN (nixos/nix)..."
    "$CONTAINER_BIN" run --rm --platform linux/amd64 \
        -v "$ROOT:/work:ro" \
        -v "$IMAGES:/out" \
        -e "HOST_UID=$(id -u)" \
        -e "HOST_GID=$(id -g)" \
        nixos/nix:latest \
        sh -eu -c '
            git config --global --add safe.directory /work
            OUT="$(nix --extra-experimental-features "nix-command flakes" build --no-link --print-out-paths /work#nixos-image)"
            rm -rf /out/nixos /out/nixos-fs.json
            cp "$OUT/nixos-fs.json" /out/nixos-fs.json
            cp -r "$OUT/nixos" /out/nixos
            chmod -R u+w /out/nixos /out/nixos-fs.json
            if [ "$(id -u)" = 0 ] && [ -n "${HOST_UID:-}" ] && [ -n "${HOST_GID:-}" ]; then
                chown -R "$HOST_UID:$HOST_GID" /out/nixos /out/nixos-fs.json
            fi
        '
fi

echo "Done! Installed NixOS image into:"
echo "  $IMAGES/nixos-fs.json"
echo "  $IMAGES/nixos/"
