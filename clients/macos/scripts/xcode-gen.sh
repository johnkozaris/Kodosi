#!/usr/bin/env bash
set -euo pipefail

source "$(dirname "${BASH_SOURCE[0]}")/../../apple/scripts/tools.sh"

mkdir -p "$client/build"
cd "$client"
KODOSI_VERSION="$(<"$root/VERSION")" \
KODOSI_MACOS_DEPLOYMENT_TARGET="$(<"$client/Config/macOSDeploymentTarget")" \
    "$xcodegen" generate --quiet --use-cache --cache-path build/xcodegen.cache
