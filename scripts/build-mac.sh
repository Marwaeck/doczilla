#!/bin/bash
# Baut DocZilla.app. Braucht Rust (rustup.rs) und Apples Command Line Tools (xcode-select --install), kein Xcode.
set -euo pipefail
cd "$(dirname "$0")/.."
# Neue Versionsnummer: app/tauri.conf.json und NEUERUNGEN.md
VERSION="${DOCZILLA_VERSION:-$(sed -n 's/.*"version": "\(.*\)".*/\1/p' app/tauri.conf.json)}"
# Hier sucht die App nach neuen Fassungen. Gefüllt wird der Ordner erst von scripts/veroeffentlichen.sh.
export DOCZILLA_UPDATES="${DOCZILLA_UPDATES:-$PWD/dist/updates}"
# Aus den Releases dieses Repositories holen auch andere Macs ihre Updates. Leer: nur der Ordner.
export DOCZILLA_REPO="${DOCZILLA_REPO-Marwaeck/doczilla}"
export TAURI_CONFIG="{\"version\":\"$VERSION\"}"
# Der Benutzername aus den Pfaden dieses Macs hat im fertigen Programm nichts zu suchen.
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=/bau"
cargo build --release -p doczilla --features tauri/custom-protocol

APP=dist/DocZilla.app
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/doczilla "$APP/Contents/MacOS/DocZilla"
cp app/icons/icon.icns "$APP/Contents/Resources/icon.icns"
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>DocZilla</string>
  <key>CFBundleDisplayName</key><string>DocZilla</string>
  <key>CFBundleIdentifier</key><string>de.doczilla.app</string>
  <key>CFBundleExecutable</key><string>DocZilla</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>CFBundleDevelopmentRegion</key><string>de</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.productivity</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSDocumentsFolderUsageDescription</key><string>DocZilla zeigt deine Dokumente an, ohne sie zu verändern.</string>
  <key>NSDesktopFolderUsageDescription</key><string>DocZilla zeigt die Dateien auf deinem Schreibtisch an, ohne sie zu verändern.</string>
  <key>NSDownloadsFolderUsageDescription</key><string>DocZilla zeigt deine Downloads an, ohne sie zu verändern.</string>
  <key>NSRemovableVolumesUsageDescription</key><string>DocZilla zeigt Dateien auf externen Laufwerken an, ohne sie zu verändern.</string>
  <key>NSNetworkVolumesUsageDescription</key><string>DocZilla zeigt Dateien auf Netzlaufwerken an, ohne sie zu verändern.</string>
</dict></plist>
PLIST
codesign --force --sign - "$APP"
codesign --verify --deep --strict "$APP"

# Update vorbereiten. Installierte Apps sehen es erst nach der Veröffentlichung.
READY="${DOCZILLA_BEREIT:-$PWD/dist/bereit}"
mkdir -p "$READY"
FILE="DocZilla-$VERSION.tar.gz"
COPYFILE_DISABLE=1 tar -czf "$READY/$FILE" -C dist DocZilla.app
SUM=$(shasum -a 256 "$READY/$FILE" | cut -d' ' -f1)
NOTES=$(awk -v v="## $VERSION" '$0 == v {on=1; next} /^## / {on=0} on && NF {gsub(/\\/, "\\\\"); gsub(/"/, "\\\""); printf "%s\\n", $0}' NEUERUNGEN.md)
printf '{"version":"%s","file":"%s","sha256":"%s","notes":"%s"}\n' "$VERSION" "$FILE" "$SUM" "$NOTES" > "$READY/.aktuell.neu"
mv "$READY/.aktuell.neu" "$READY/aktuell.json"
echo "Fertig: $APP, Version $VERSION. Noch nicht veröffentlicht, das Update wartet in $READY"
