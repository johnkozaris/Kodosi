#!/usr/bin/env bash

kodosi_android_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
kodosi_root=$(cd "$kodosi_android_dir/../.." && pwd)
kodosi_main=$(python3 "$kodosi_root/scripts/dev/worktree.py" root)

source "$kodosi_root/scripts/dev/rust-tools.env"

kodosi_ndk_version=$(sed -n 's/^ndk = "\(.*\)"$/\1/p' "$kodosi_android_dir/gradle/libs.versions.toml")
kodosi_min_sdk=$(sed -n 's/^minSdk = "\(.*\)"$/\1/p' "$kodosi_android_dir/gradle/libs.versions.toml")

if [[ -z ${JAVA_HOME:-} && -x "$kodosi_main/.tools/java/bin/java" ]]; then
    export JAVA_HOME="$kodosi_main/.tools/java"
fi

if [[ $(uname -s) == Darwin ]]; then
    export ANDROID_HOME="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
    if [[ -z ${JAVA_HOME:-} ]]; then
        for major in 27 25 21; do
            prefix=$(brew --prefix "openjdk@$major" 2>/dev/null) || continue
            jdk="$prefix/libexec/openjdk.jdk/Contents/Home"
            if [[ -x "$jdk/bin/java" ]]; then
                export JAVA_HOME="$jdk"
                break
            fi
        done
    fi
else
    export ANDROID_HOME="${ANDROID_HOME:-$kodosi_main/.tools/android/sdk}"
    export JAVA_HOME="${JAVA_HOME:-$kodosi_main/.tools/java}"
fi

export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$ANDROID_HOME/ndk/$kodosi_ndk_version}"
export GRADLE_USER_HOME="${GRADLE_USER_HOME:-$kodosi_main/clients/android/.tools/gradle}"
export PATH="$kodosi_main/.tools/rust/cargo-ndk-$CARGO_NDK_VERSION/bin:$PATH"
