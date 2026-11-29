#!/usr/bin/env bash
# Builds photoflow, installs it as ~/.local/bin/photoflow (replacing an earlier one) and runs
# `photoflow setup`, which installs the darktable script and styles. Restart darktable afterwards.
set -euo pipefail
cd "$(dirname "$0")"
cargo build --release
mkdir -p ~/.local/bin
cp -f target/release/photoflow ~/.local/bin/photoflow
# the installed program, so the darktable script records its path
~/.local/bin/photoflow setup
