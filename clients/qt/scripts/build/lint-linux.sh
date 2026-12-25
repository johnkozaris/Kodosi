#!/usr/bin/env bash
set -euo pipefail

source "$(dirname "${BASH_SOURCE[0]}")/tools.sh"

python3 scripts/build/verify-dependency-pins.py
python3 scripts/release/verify-native-license-evidence.py
python3 scripts/build/generate-icons.py --check

if grep -rnE '"#[0-9a-fA-F]{3,8}"|Qt\.(rgba|hsla|hsva)\(|"(white|black)"' src/qml --include='*.qml' --exclude-dir={Theme,Controls,Signs,Surfaces}; then
    echo "Take colors from KodosiTheme or from a control: clients/qt/DESIGN.md." >&2
    exit 1
fi

"$cmake" --preset dev
"$cmake" --build build/dev --target all_qmllint
"$cmake" --build build/dev --target kodosi-translations-check
diff -rq i18n build/dev/src/translations-check || {
    echo "Run: cd clients/qt && .tools/cmake/bin/cmake --build build/dev --target kodosi-translations-update" >&2
    exit 1
}
