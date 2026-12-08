#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"
command -v structurizr >/dev/null 2>&1 || { echo "Error: structurizr is not installed." >&2; exit 1; }
structurizr validate -w workspace.dsl
structurizr export -w workspace.dsl -f svg -o .
