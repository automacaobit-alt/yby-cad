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
printf '%s\n' hw.lcd.width=1220 hw.lcd.height=2712 hw.lcd.density=528 hw.keyboard=no >> "$ANDROID_AVD_HOME/teste.avd/config.ini"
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
"$adb" shell cmd locale set-app-locales br.com.ybycad --locales pt-BR || true
"$adb" logcat -c
"$adb" shell am start -W -n br.com.ybycad/.MainActivity
photo() { "$adb" exec-out screencap -p > "$out/$1.png"; echo "$1 at ${SECONDS}s"; }
for t in 5 15 30 60 100; do sleep $((t <= 5 ? 5 : t / 2)); photo "abrir-$t"; done
"$adb" shell wm user-rotation lock 1; sleep 15; photo deitado
"$adb" shell input tap 1356 610; sleep 5; photo toque
"$adb" shell input swipe 1200 500 1600 800 600; sleep 5; photo arrastar
sleep 25; photo fim
# Held upright: a double tap on the tab's name asks for a new one, with the keyboard up.
"$adb" shell wm user-rotation lock 0; sleep 12; photo em-pe
keyboard() { "$adb" shell dumpsys input_method | grep -o -m1 'mInputShown=[a-z]*' | sed "s/^/$1: /" | tee -a "$out/teclado.txt" || true; }
keyboard antes
"$adb" shell input tap 600 1150; sleep 8; photo projeto
"$adb" shell "input tap ${NOME:-690 66}; input tap ${NOME:-690 66}"; sleep 6; keyboard nome; photo nome
"$adb" shell input text Suporte; "$adb" shell input keyevent 66; sleep 5; keyboard depois; photo nome-novo
# Save As (Ctrl+Shift+S) asks for a folder; the file is there, and Save writes to it again.
press() { # the button of an Android window, by its text
  "$adb" shell uiautomator dump /sdcard/tela.xml > /dev/null 2>&1 || true
  local at
  at=$("$adb" shell cat /sdcard/tela.xml | tr '>' '\n' | grep -iE "text=\"($1)\"" | grep -oE 'bounds="[^"]*"' | head -1 | tr -c '0-9\n' ' ') || true
  [ -n "$at" ] || { echo "no button: $1"; return 0; }
  # shellcheck disable=SC2086
  set -- $at
  "$adb" shell input tap $((($1 + $3) / 2)) $((($2 + $4) / 2))
}
files() { "$adb" shell 'cd /sdcard/Download && stat -c "%y %s %n" *' | sed "s/^/$1: /" | tee -a "$out/arquivos.txt" || true; }
"$adb" shell input keycombination 113 59 47; sleep 8; photo salvar-como
press 'SAVE|SALVAR'; sleep 8; photo salvo; files salvo
sleep 3; "$adb" shell input keycombination 113 47; sleep 8; photo salvo-de-novo; files de-novo
# Closed and opened again, the design is among the recent ones and opens from its folder.
"$adb" shell am force-stop br.com.ybycad
"$adb" shell am start -W -n br.com.ybycad/.MainActivity; sleep 60; photo reaberto
"$adb" shell input tap ${RECENTE:-600 2376}; sleep 10; photo recente
# A realistic photo from start to finish: started with `teste`, the page answers this computer.
"$adb" shell am force-stop br.com.ybycad
"$adb" shell am start -W -n br.com.ybycad/.MainActivity --ez teste true; sleep 45
"$adb" forward tcp:9333 "localabstract:webview_devtools_remote_$("$adb" shell pidof br.com.ybycad | tr -d '\r')"
photographed=0
node --experimental-websocket "$(dirname "$0")/foto.mjs" 9333 "'$adb' exec-out screencap -p > '$out/foto-janela.png'" "$adb" "$out" 2>&1 | tee "$out/foto.txt" || photographed=1
photo foto
"$adb" shell dumpsys meminfo br.com.ybycad > "$out/memoria.txt" || true
"$adb" shell dumpsys package com.google.android.webview | grep -m1 versionName | tee "$out/webview.txt" || true
"$adb" logcat -d > "$out/registro.txt"
grep -E 'YBYCAD|AndroidRuntime' "$out/registro.txt" | cut -c1-400 | tail -60 || true
"$adb" shell pidof br.com.ybycad
[ "$photographed" = 0 ] || { echo "the realistic photo failed"; exit 1; }
