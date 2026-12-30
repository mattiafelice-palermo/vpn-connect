#!/bin/bash
# Builds the app from Git Bash. Usage: build.sh <work folder with a short path> [gradle tasks]
set -e
SRC=$(cd "$(dirname "$0")" && pwd); W=$1; shift
mkdir -p "$W/app" "$W/jniLibs"
for d in java test-java res debug-res; do rm -rf "$W/$d"; cp -r "$SRC/$d" "$W/"; done
cp "$SRC"/{AndroidManifest.xml,build.gradle.kts,settings.gradle.kts,gradle.properties} "$W/"; cp "$SRC/app.gradle.kts" "$W/app/build.gradle.kts"
for a in arm64-v8a:arm64 x86_64:x86_64; do
  mkdir -p "$W/jniLibs/${a%:*}"
  MSYS_NO_PATHCONV=1 wsl -e bash -c "cat ~/vpn-android-tools/out/${a#*:}/libopenconnect.so" > "$W/jniLibs/${a%:*}/libopenconnect.so"
done
export JAVA_HOME="$HOME/Android/jdk-17.0.21.1+2" ANDROID_HOME="$HOME/Android/Sdk"
[ $# -gt 0 ] || set -- assembleDebug assembleRelease testDebugUnitTest
cd "$W" && "$HOME/Android/gradle-8.11.1/bin/gradle" --offline --console=plain -q "$@"
