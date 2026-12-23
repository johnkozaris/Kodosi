#!/usr/bin/env bash
set -euo pipefail

source "$(dirname "${BASH_SOURCE[0]}")/tools.sh"

"$cmake" --preset windows-dev
"$cmake" --build --preset windows-dev
"$ctest" --preset windows-dev
