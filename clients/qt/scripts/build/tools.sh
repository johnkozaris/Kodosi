#!/usr/bin/env bash

# Goes to clients/qt, puts the tools there and names cmake and ctest. For the scripts that build the app.
qt=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
cd "$qt"

./scripts/build/install-tools.sh
cmake="$qt/.tools/cmake/bin/cmake"
ctest="$qt/.tools/cmake/bin/ctest"

case "$(uname -s)" in
    MINGW* | MSYS*)
        # shellcheck disable=SC1091
        source ../../scripts/dev/windows-env.sh
        kodosi_windows_env
        cmake+=.exe
        ctest+=.exe
        ;;
esac
