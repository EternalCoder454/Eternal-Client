#!/usr/bin/env bash
# Removes what install.sh installed, and the game build the launcher
# installed. Game data in ~/.local/share/eternal-client (worlds, settings,
# accounts, downloaded assets) is kept.
set -euo pipefail
DATA_DIR="${XDG_DATA_HOME:-${HOME}/.local/share}/eternal-client"
rm -f "${HOME}/.local/bin/eternal-client" \
      "${HOME}/.local/share/applications/eternal-client.desktop" \
      "${HOME}/.local/share/icons/hicolor/scalable/apps/eternal-client.svg"
rm -rf "${DATA_DIR}/launcher/dist" "${DATA_DIR}/launcher/game"
command -v kbuildsycoca6 >/dev/null && kbuildsycoca6 >/dev/null 2>&1 || true
echo "Uninstalled Eternal Client."
