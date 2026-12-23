#!/usr/bin/env bash
set -euo pipefail

mode=all
case "${1:-}" in
    "" | --all) mode=all ;;
    --desktop) mode=desktop ;;
    --listen) mode=listen ;;
    *)
        echo "usage: $0 [--desktop|--listen]" >&2
        exit 64
        ;;
esac

source "$(dirname "${BASH_SOURCE[0]}")/../../apple/scripts/tools.sh"

cd "$client"
case "$mode" in
    all)
        format_paths=(App Sources Tests Package.swift Listen/Sources Listen/Tests ../apple/Sources ../apple/Tests ../apple/Package.swift)
        lint_paths=(App Sources Tests Listen/Sources Listen/Tests ../apple/Sources ../apple/Tests)
        ;;
    desktop)
        format_paths=(App Sources Tests Package.swift ../apple/Sources ../apple/Tests ../apple/Package.swift)
        lint_paths=(App Sources Tests ../apple/Sources ../apple/Tests)
        ;;
    listen)
        format_paths=(Listen/Sources Listen/Tests Package.swift)
        lint_paths=(Listen/Sources Listen/Tests)
        ;;
esac

if [[ -n ${CI:-} ]]; then
    "$swiftformat" "${format_paths[@]}" --lint
else
    "$swiftformat" "${format_paths[@]}" --quiet
fi
"$swiftlint" lint --strict --quiet "${lint_paths[@]}"
if [[ $mode != listen ]]; then
    python3 "$root/clients/apple/scripts/generate-icons.py" --check
fi
