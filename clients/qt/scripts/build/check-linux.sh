#!/usr/bin/env bash
set -euo pipefail

source "$(dirname "${BASH_SOURCE[0]}")/tools.sh"

"$cmake" --preset dev
"$cmake" --build --preset dev
"$cmake" --build build/dev --target test_prep/all
"$ctest" --preset dev
