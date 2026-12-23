#!/usr/bin/env bash
set -euo pipefail

source "$(dirname "${BASH_SOURCE[0]}")/../../apple/scripts/tools.sh"

mkdir -p "$client/build"
cd "$client"
KODOSI_VERSION="$(<"$root/VERSION")" \
KODOSI_BUILD="${KODOSI_BUILD:-1}" \
KODOSI_IOS_DEPLOYMENT_TARGET="$(<"$root/clients/apple/Config/iOSDeploymentTarget")" \
    "$xcodegen" generate --quiet --use-cache --cache-path build/xcodegen.cache
