#!/bin/bash
set -euo pipefail
version=2.11.0
sha256=34940e60a4f8a0b1c3bcbb8a6ecc15a0708b55d0b667e9a3bfc732df354bb89e
mkdir "$1"
cd "$1"
curl --proto '=https' --proto-redir '=https' --fail --silent --show-error --location --retry 3 \
    "https://github.com/sparkle-project/Sparkle/releases/download/$version/Sparkle-$version.tar.xz" -o Sparkle.tar.xz
printf '%s  Sparkle.tar.xz\n' "$sha256" | shasum -a 256 -c -
tar -xf Sparkle.tar.xz
