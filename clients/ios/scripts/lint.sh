#!/usr/bin/env bash
set -euo pipefail

source "$(dirname "${BASH_SOURCE[0]}")/../../apple/scripts/tools.sh"

cd "$client"
if [[ -n ${CI:-} ]]; then
    "$swiftformat" App Sources Tests TestHost Notifications Talk Share Package.swift --lint
else
    "$swiftformat" App Sources Tests TestHost Notifications Talk Share Package.swift --quiet
fi
"$swiftlint" lint --strict --quiet App Sources Tests TestHost Notifications Talk Share
python3 "$root/clients/apple/scripts/generate-icons.py" --check
