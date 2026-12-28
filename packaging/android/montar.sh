#!/usr/bin/env bash
# Builds the Android app (APK) around the browser version, with the Android SDK's own tools.
#   packaging/android/montar.sh <browser version folder> <version> <version code> <output.apk>
set -euo pipefail
web=$(realpath "$1") version=$2 code=$3 out=$(realpath -m "$4")
here=$(cd "$(dirname "$0")" && pwd)
sdk=${ANDROID_HOME:?ANDROID_HOME is not set}
tools=$(ls -d "$sdk"/build-tools/*/ | grep -E '/[0-9.]+/$' | sort -V | tail -1)
platform=$(ls -d "$sdk"/platforms/android-3[4-9]/ | sort -V | tail -1)
echo "tools: $tools platform: $platform"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/assets" "$work/classes" "$work/dex" "$(dirname "$out")"
cp -r "$web" "$work/assets/web"
cp "$here/android.js" "$work/assets/web/"
rm -f "$work/assets/web/sw.js"
sed -i '0,/<head>/s//<head><script src="android.js"><\/script>/' "$work/assets/web/index.html"
grep -q 'android.js' "$work/assets/web/index.html"
"$tools/aapt2" compile --dir "$here/res" -o "$work/res.zip"
"$tools/aapt2" link -I "$platform/android.jar" --manifest "$here/AndroidManifest.xml" -A "$work/assets" \
  --min-sdk-version 28 --target-sdk-version 34 --version-code "$code" --version-name "$version" \
  --java "$work/gen" -o "$work/base.apk" "$work/res.zip"
find "$here/java" "$work/gen" -name '*.java' > "$work/sources"
javac -Xlint:all,-options,-deprecation -source 11 -target 11 -classpath "$platform/android.jar" -d "$work/classes" "@$work/sources"
find "$work/classes" -name '*.class' > "$work/compiled"
"$tools/d8" --release --min-api 28 --lib "$platform/android.jar" --output "$work/dex" "@$work/compiled"
(cd "$work/dex" && zip -q "$work/base.apk" classes.dex)
"$tools/zipalign" -f 4 "$work/base.apk" "$work/aligned.apk"
if [ -n "${YBY_CHAVE_ANDROID:-}" ]; then
  # The app's own key (base64 of a PKCS#12 file): each version installs over the one before.
  (umask 077 && printf %s "$YBY_CHAVE_ANDROID" | base64 -d > "$work/key.p12")
  "$tools/apksigner" sign --ks "$work/key.p12" --ks-type PKCS12 --ks-pass env:YBY_SENHA_ANDROID \
    --out "$out" "$work/aligned.apk"
else
  # A test key, new each time: another build installs only after this one is removed.
  echo '::warning::sem a chave do aplicativo: assinado com uma chave de teste'
  keytool -genkeypair -keystore "$work/key.jks" -storepass android -keypass android -alias teste \
    -keyalg RSA -keysize 2048 -validity 3650 -dname 'CN=YBY CAD teste'
  "$tools/apksigner" sign --ks "$work/key.jks" --ks-pass pass:android --out "$out" "$work/aligned.apk"
fi
"$tools/apksigner" verify --verbose --print-certs "$out"
ls -l "$out"
