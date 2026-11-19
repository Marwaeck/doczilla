#!/bin/bash
# DocZilla auf GitHub hochladen.
# Doppelklick im Finder genügt. Beim ersten Mal wird das Repo angelegt,
# danach werden nur noch die neuesten Änderungen hochgeladen.
# Zum Schluss liegt eine Arbeitskopie unter ~/Documents/GitRepos/doczilla.

REPO_NAME="doczilla"
SICHTBARKEIT="private"   # "public" eintragen, wenn es jeder sehen darf
BESCHREIBUNG="DocZilla – Dokumente und lokales E-Mail-Postfach durchsuchen, mit Vorschaubildern, ohne etwas zu verschieben (macOS & Windows)"

cd "$(dirname "$0")" || exit 1

ende() {
  echo
  read -r -p "Fertig – Enter drücken zum Schließen …" _
  exit "$1"
}

echo "== DocZilla → GitHub =="
echo

if ! command -v git >/dev/null 2>&1; then
  echo "git fehlt. Bitte im Terminal 'xcode-select --install' ausführen."
  ende 1
fi
if ! command -v gh >/dev/null 2>&1; then
  echo "Das GitHub-Programm 'gh' fehlt. Installation: 'brew install gh'"
  ende 1
fi
if ! gh auth status >/dev/null 2>&1; then
  echo "Bitte zuerst bei GitHub anmelden – es öffnet sich der Browser."
  gh auth login --web --git-protocol https || ende 1
fi

KONTO="$(gh api user --jq .login)"
echo "Angemeldet als: $KONTO"

# Git-Repo vorbereiten
if [ ! -d .git ]; then
  git init -q -b main
fi
git branch -M main

# Alles Neue festhalten
git add -A
if ! git diff --cached --quiet; then
  git commit -q -m "DocZilla – Stand $(date '+%d.%m.%Y %H:%M')"
  echo "Änderungen gespeichert."
else
  echo "Keine neuen Änderungen seit dem letzten Speichern."
fi

# Repo auf GitHub anlegen (falls noch nicht vorhanden) und hochladen
if gh repo view "$KONTO/$REPO_NAME" >/dev/null 2>&1; then
  echo "Repo $KONTO/$REPO_NAME gibt es schon – lade hoch …"
  if git remote get-url origin >/dev/null 2>&1; then
    git remote set-url origin "https://github.com/$KONTO/$REPO_NAME.git"
  else
    git remote add origin "https://github.com/$KONTO/$REPO_NAME.git"
  fi
  git push -u origin main || ende 1
else
  echo "Lege Repo $KONTO/$REPO_NAME an ($SICHTBARKEIT) …"
  git remote remove origin >/dev/null 2>&1
  gh repo create "$KONTO/$REPO_NAME" "--$SICHTBARKEIT" \
    --description "$BESCHREIBUNG" --source=. --remote=origin --push || ende 1
fi

echo
echo "Erledigt: https://github.com/$KONTO/$REPO_NAME"

# Arbeitskopie unter Dokumente/GitRepos anlegen bzw. aktualisieren
ZIEL="$HOME/Documents/GitRepos/$REPO_NAME"
echo
if [ -d "$ZIEL/.git" ]; then
  echo "Arbeitskopie gibt es schon: $ZIEL – hole den neuesten Stand …"
  git -C "$ZIEL" pull --ff-only || echo "Hinweis: Dort gibt es eigene Änderungen, bitte selbst zusammenführen."
elif [ -e "$ZIEL" ]; then
  echo "Hinweis: $ZIEL existiert schon, ist aber kein Git-Ordner – nichts verändert."
else
  mkdir -p "$HOME/Documents/GitRepos"
  git clone "https://github.com/$KONTO/$REPO_NAME.git" "$ZIEL" || ende 1
  echo "Arbeitskopie angelegt: $ZIEL"
fi
[ -d "$ZIEL" ] && open "$ZIEL"
echo "Ab jetzt kannst du dort weiterarbeiten."
ende 0
