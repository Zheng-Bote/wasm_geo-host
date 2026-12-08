#!/usr/bin/env bash
# Renders every NN-*.d2 diagram to SVG (TALA layout), then the Structurizr C4 view (ADR 0020).
# Files starting with "_" are shared imports, not diagrams.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"
command -v d2 >/dev/null 2>&1 || { echo "Error: d2 is not installed." >&2; exit 1; }
for source in [0-9]*.d2; do
  d2 --layout=tala "$source" "${source%.d2}.svg"
done
if [ -x structurizr/render.sh ]; then
  structurizr/render.sh
fi
