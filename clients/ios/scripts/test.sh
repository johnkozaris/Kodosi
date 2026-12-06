#!/usr/bin/env bash
set -euo pipefail

client=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
root=$(cd "$client/../.." && pwd)
main=$(python3 "$root/scripts/dev/worktree.py" root)
simulator="${KODOSI_IOS_SIMULATOR:-Kodosi iPhone 17 Pro Check}"

sim_id=$("$client/scripts/prepare-simulator.sh" "$simulator")
xcrun simctl bootstatus "$sim_id" -b >/dev/null &
boot=$!
"$client/scripts/xcode-gen.sh"
cd "$client"

build=(xcodebuild -project KodosiMobile.xcodeproj -scheme KodosiMobileTests -configuration Debug COMPILER_INDEX_STORE_ENABLE=NO)
if [[ -n ${GITHUB_ACTIONS:-} ]]; then
    derived="$RUNNER_TEMP/ios-test-build"
    time "${build[@]}" -derivedDataPath "$derived" -destination 'generic/platform=iOS Simulator' \
        ARCHS=arm64 COMPILATION_CACHE_ENABLE_CACHING=YES "COMPILATION_CACHE_CAS_PATH=$RUNNER_TEMP/ios-compiler-cache" \
        SWIFT_ENABLE_PREFIX_MAPPING=YES CLANG_ENABLE_PREFIX_MAPPING=YES -showBuildTimingSummary build-for-testing
    wait "$boot"
    time xcodebuild -xctestrun "$derived"/Build/Products/KodosiMobileTests_*.xctestrun \
        -destination "id=$sim_id" -parallel-testing-enabled NO test-without-building
    exit
fi

if [[ $main != "$root" ]]; then
    build+=(-derivedDataPath "$client/build/DerivedData" "COMPILATION_CACHE_CAS_PATH=$HOME/Library/Developer/Xcode/DerivedData/CompilationCache.noindex")
fi
"${build[@]}" -destination "id=$sim_id" -quiet test
