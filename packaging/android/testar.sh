#!/usr/bin/env bash
# Opens the app in an Android emulator the size of a Poco X7 Pro and takes pictures of it.
#   packaging/android/testar.sh <app.apk> <pictures folder>
set -euo pipefail
apk=$(realpath "$1"); mkdir -p "$2"; out=$(realpath "$2")
sdk=${ANDROID_HOME:?ANDROID_HOME is not set}
manager=$(ls -d "$sdk"/cmdline-tools/*/bin | sort -V | tail -1)
image='system-images;android-35;google_apis;x86_64'
# Both tools look here; otherwise each has a default of its own.
export ANDROID_AVD_HOME=$HOME/.android/avd
mkdir -p "$ANDROID_AVD_HOME"
(yes 2> /dev/null || true) | "$manager/sdkmanager" --install emulator platform-tools "$image" > /dev/null
echo no | "$manager/avdmanager" create avd -n teste -k "$image" --force
sed -i '/^hw\.lcd\./d;/^skin\./d' "$ANDROID_AVD_HOME/teste.avd/config.ini"
printf '%s\n' hw.lcd.width=1220 hw.lcd.height=2712 hw.lcd.density=440 >> "$ANDROID_AVD_HOME/teste.avd/config.ini"
adb=$sdk/platform-tools/adb
"$sdk/emulator/emulator" -avd teste -no-window -no-audio -no-boot-anim -no-snapshot -gpu swiftshader_indirect \
  -memory 6144 -cores 4 > "$out/emulador.txt" 2>&1 &
trap '"$adb" emu kill > /dev/null 2>&1 || true' EXIT
timeout 120 "$adb" wait-for-device
timeout 300 bash -c 'until [ "$("$0" shell getprop sys.boot_completed | tr -d "\r")" = 1 ]; do sleep 2; done' "$adb"
"$adb" shell wm size
"$adb" shell wm user-rotation lock 0
"$adb" shell settings put secure immersive_mode_confirmations confirmed
"$adb" install "$apk"
"$adb" logcat -c
"$adb" shell am start -W -n br.com.ybycad/.MainActivity
photo() { "$adb" exec-out screencap -p > "$out/$1.png"; echo "$1 at ${SECONDS}s"; }
for t in 5 15 30 60 100; do sleep $((t <= 5 ? 5 : t / 2)); photo "abrir-$t"; done
"$adb" shell wm user-rotation lock 1; sleep 15; photo deitado
"$adb" shell input tap 1356 610; sleep 5; photo toque
"$adb" shell input swipe 1200 500 1600 800 600; sleep 5; photo arrastar
sleep 25; photo fim
"$adb" shell dumpsys meminfo br.com.ybycad > "$out/memoria.txt" || true
"$adb" shell dumpsys package com.google.android.webview | grep -m1 versionName | tee "$out/webview.txt" || true
"$adb" logcat -d > "$out/registro.txt"
grep -E 'YBYCAD|AndroidRuntime' "$out/registro.txt" | cut -c1-400 | tail -60 || true
"$adb" shell pidof br.com.ybycad
