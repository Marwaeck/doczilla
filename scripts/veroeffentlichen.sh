#!/bin/bash
# Stellt die zuletzt gebaute Version als Release auf GitHub bereit. Vorher: scripts/build-mac.sh
# Braucht das GitHub-Programm gh, einmal angemeldet mit "gh auth login".
set -euo pipefail
cd "$(dirname "$0")/.."
REPO="${DOCZILLA_REPO:-Marwaeck/doczilla}"
DIR="${DOCZILLA_BEREIT:-$PWD/dist/bereit}"
LOCAL="${DOCZILLA_UPDATES:-$PWD/dist/updates}"
VERSION=$(sed -n 's/.*"version": "\(.*\)".*/\1/p' app/tauri.conf.json)
FILE="$DIR/DocZilla-$VERSION.tar.gz"

grep -q "\"version\":\"$VERSION\"" "$DIR/aktuell.json" || { echo "Version $VERSION ist noch nicht gebaut. Zuerst: scripts/build-mac.sh"; exit 1; }
SUM=$(shasum -a 256 "$FILE" | cut -d' ' -f1)
grep -q "\"sha256\":\"$SUM\"" "$DIR/aktuell.json" || { echo "Archiv und Beschreibung passen nicht zusammen. Bitte neu bauen."; exit 1; }
[ -z "$(git status --porcelain)" ] || { echo "Es gibt nicht gespeicherte Änderungen. Bitte zuerst committen."; exit 1; }
COMMIT=$(git rev-parse HEAD)
gh api "repos/$REPO/commits/$COMMIT" --silent || { echo "Der gebaute Stand liegt noch nicht auf GitHub. Bitte zuerst hochladen."; exit 1; }

# Als Entwurf anlegen und erst mit beiden Dateien veröffentlichen, damit kein Mac ein halbes Update sieht.
awk -v v="## $VERSION" '$0 == v {on=1; next} /^## / {on=0} on' NEUERUNGEN.md > "$DIR/.neuerungen.md"
gh release create "v$VERSION" "$FILE" "$DIR/aktuell.json" --repo "$REPO" --target "$COMMIT" --title "DocZilla $VERSION" --notes-file "$DIR/.neuerungen.md" --draft
gh release edit "v$VERSION" --repo "$REPO" --draft=false --latest
rm -f "$DIR/.neuerungen.md"

# Jetzt auch auf diesem Mac anbieten. Die Beschreibung kommt zuletzt, damit die App nie ein halbes Update sieht.
mkdir -p "$LOCAL"
cp "$FILE" "$LOCAL/"
cp "$DIR/aktuell.json" "$LOCAL/.aktuell.neu"
mv "$LOCAL/.aktuell.neu" "$LOCAL/aktuell.json"
echo "DocZilla $VERSION ist auf GitHub bereit."
