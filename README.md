<p align="center"><img src="assets/icon.png" width="160" alt="DocZilla-Icon"></p>

# DocZilla

**Alles finden. Nichts verschieben.**

DocZilla durchsucht deine Dokumente und dein lokales E-Mail-Postfach – direkt dort, wo sie liegen.
Es wird nichts kopiert, verschoben oder verändert: DocZilla merkt sich nur, *wo* eine Datei liegt und *welche Wörter* darin stehen.

## Funktionen

- **Suchorte frei wählen** – beliebige Ordner hinzufügen, an- und abschalten (Standard: Dokumente, Schreibtisch, Downloads).
- **Volltextsuche** in Dateinamen und Inhalten, mit markierten Treffern und Vorschau.
- **Vorschaubilder** jedes Dokuments (auf dem Mac über Quick Look), als Liste oder Kacheln.
- **Viele Formate**: PDF, Word (DOCX, ältere DOC grob), Excel (XLSX, CSV), PowerPoint (PPTX), OpenDocument, RTF, Text, Markdown, HTML, EPUB; Apple-iWork-Dateien und Bilder nach Dateiname.
- **Filter** nach Art (PDF, Texte, Tabellen, Präsentationen …) und nach Suchort, Sortierung nach Treffer, Datum, Name oder Größe.
- **Öffnen**, **im Finder zeigen** oder **Pfad kopieren** mit einem Klick.
- **E-Mail-Suche ohne Zugriff auf das Konto**: liest die lokale Kopie von Apple Mail, Thunderbird oder Ordnern mit `.eml`/`.emlx`/`.mbox` – nur lesend, kein Login, keine Verbindung zum Mail-Server. Betreff, Absender, Text und Anhangnamen sind durchsuchbar.
- **Schnelles Aktualisieren**: Unveränderte Dateien werden aus dem letzten Durchlauf übernommen.

## Hinweis für macOS

Apple Mail legt das Postfach in einem geschützten Ordner ab. Damit DocZilla es lesen kann, unter
*Systemeinstellungen › Datenschutz & Sicherheit › Festplattenvollzugriff* DocZilla (bzw. das Terminal, aus dem es gestartet wird) erlauben. DocZilla zeigt dafür einen Hinweis mit Knopf an.

## Starten

Voraussetzung: [Rust](https://rustup.rs)

```sh
cargo run --release
```

Der Suchindex und die Einstellungen liegen im Benutzer-Datenordner (`~/Library/Application Support/DocZilla` auf macOS).

## Auf GitHub hochladen

Doppelklick auf `github-hochladen.command`: Beim ersten Mal wird das Repo `doczilla` (privat) angelegt, danach wird jeweils der neueste Stand hochgeladen. Zum Schluss legt das Skript eine Arbeitskopie unter `~/Documents/GitRepos/doczilla` an (oder aktualisiert sie) – dort kannst du weiterarbeiten. Voraussetzung: das GitHub-Programm `gh` (`brew install gh`).

## Technik

Rust mit [egui/eframe](https://github.com/emilk/egui). Das Icon wird im Code gezeichnet (`assets/icon.png` ist daraus exportiert).
