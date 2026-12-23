# Sourced by the scripts of both apps: where the app and the repository are, and the pinned tools.
# shellcheck shell=bash
client=$(cd "$(dirname "${BASH_SOURCE[1]}")/.." && pwd)
root=$(cd "$client/../.." && pwd)

"$root/clients/apple/scripts/install-tools.sh"
source "$root/clients/apple/Tools.env"

tools=$(python3 "$root/scripts/dev/worktree.py" root)/clients/apple/.tools
swiftformat=$tools/swiftformat-$SWIFTFORMAT_VERSION/swiftformat
swiftlint=$tools/swiftlint-$SWIFTLINT_VERSION/swiftlint
xcodegen=$tools/xcodegen-$XCODEGEN_VERSION/bin/xcodegen
