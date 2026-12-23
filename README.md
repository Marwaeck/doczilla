# DocZilla

Mac-App, die lokale Dateien an einem Ort zeigt und ordnet, ohne die Originale anzufassen. Kern in Rust, Fenster über Tauri 2, Oberfläche ohne Framework.

- `core/`: Einlesen, Regeln, Suche, E-Mail-Anhänge, Vorschau, Datenbankprüfung. Selbsttests: `cargo test`
- `ocr/`: Texterkennung mit dem Vision-Framework von macOS
- `app/`: Fenster, Menü, Dialoge, Dateiauslieferung an die Oberfläche
- `ui/`: Oberfläche. `ui/vendor` enthält pdf.js, highlight.js, mammoth und die Codicons
- `scripts/build-mac.sh`: baut `dist/DocZilla.app` (Rust und Command Line Tools genügen)

Die Datenbank liegt in `~/Library/Application Support/de.doczilla.app/`. Zum Ausprobieren mit eigener Datenbank: `DocZilla --data ORDNER`.

Grundregel: Originale werden nur gelesen. Einzige Ausnahme ist `core/src/mover.rs`, aufgerufen nach Bestätigung. Auf ein anderes Laufwerk heißt: kopieren, Prüfsumme vergleichen, dann Original in den Papierkorb.

Die zentrale Ablage (`core/src/engine/filing.rs`, `ui/js/filing.js`) ist anfangs ausgeschaltet. Jede Bewegung steht vorher in der Tabelle `moves`, dadurch lässt sich ein Absturz beim nächsten Start klären und jede Datei zurücklegen. Regeln lösen nie eine Bewegung aus.

Rechnungsdaten liest `core/src/invoice.rs` aus dem erfassten Text, `core/src/engine/bills.rs` speichert sie und berechnet die Erinnerungen, `core/src/overview.rs` schreibt das PDF. Mitteilungen plant `app/src/remind.rs`, bei `--data` nur mit gesetzter Variable `DOCZILLA_MITTEILUNGEN`.

Absender und Datum aller übrigen Dokumente liest `core/src/letter.rs`. Eigene Angaben stehen in `file_meta` und gehen vor, die Rangfolge steht in `core/src/engine/facts.rs`, ebenso eigene Felder und Verknüpfungen. PDF-Seiten stellt `core/src/pages.rs` neu zusammen, geschrieben wird nur in Dateien, die es noch nicht gibt. Beim Zusammenstellen entfallen Lesezeichen und eingebettete Anhänge, beim reinen Drehen bleiben sie.

## Updates

`scripts/build-mac.sh` legt jede Fassung als Archiv samt `aktuell.json` in `dist/bereit` ab (änderbar über `DOCZILLA_BEREIT`). Erst `scripts/veroeffentlichen.sh` stellt dieselben zwei Dateien als Release auf GitHub bereit und kopiert sie nach `dist/updates` (`DOCZILLA_UPDATES`). Die App sucht in beiden Quellen nach einer höheren Versionsnummer, prüft Prüfsumme, Kennung, Version und Signatur, sichert die Datenbank und tauscht das Paket in einem Schritt aus (`app/src/update.rs`).

Neue Version: Nummer in `app/tauri.conf.json` erhöhen und `NEUERUNGEN.md` ergänzen.

Weil das Repository privat ist, braucht jeder Mac einmalig das Programm `gh` und `gh auth login`. Wer in dieses Repository schreiben darf, kann Updates ausliefern: Eine eigene Signatur mit Entwicklerzertifikat gibt es noch nicht.

## Apple Mail

DocZilla liest `~/Library/Mail` nur. macOS verlangt dafür den Festplattenvollzugriff.
