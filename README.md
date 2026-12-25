# DocZilla

**Alles finden. Nichts verschieben.**

DocZilla ordnet die Dokumente auf deinem Mac nach Kategorien, Tags und eigenen Ordnern. Die Dateien selbst bleiben genau dort, wo sie liegen.

[Homepage](https://marwaeck.github.io/doczilla/) | [Herunterladen](https://github.com/Marwaeck/doczilla/releases/latest) | [Installation](https://marwaeck.github.io/doczilla/installation/)

![DocZilla mit einem eigenen Ordner, einer geöffneten Rechnung und ihren Eigenschaften](docs/bilder/uebersicht.webp)

Für Macs mit Apple-Chip ab macOS 13. Beim ersten Öffnen warnt macOS, weil DocZilla nicht bei Apple angemeldet ist. Die Installationsseite erklärt, was dann zu tun ist.

## Für Entwickler

Mac-App, die lokale Dateien an einem Ort zeigt und ordnet, ohne die Originale anzufassen. Kern in Rust, Fenster über Tauri 2, Oberfläche ohne Framework.

- `core/`: Einlesen, Regeln, Suche, E-Mail-Anhänge, Vorschau, Datenbankprüfung. Selbsttests: `cargo test`
- `ocr/`: Texterkennung mit dem Vision-Framework von macOS
- `iphone/`: Server für die Oberfläche auf dem iPhone, sie liegt in `ui/iphone`. Zum Ausprobieren ohne Mac: `cargo run -p doczilla-iphone --example probe -- DATENORDNER PORT`
- `app/`: Fenster, Menü, Dialoge, Dateiauslieferung an die Oberfläche
- `ui/`: Oberfläche. `ui/vendor` enthält pdf.js, highlight.js, mammoth und die Codicons
- `scripts/build-mac.sh`: baut `dist/DocZilla.app` (Rust und Command Line Tools genügen)

Die Datenbank liegt in `~/Library/Application Support/de.doczilla.app/`. Zum Ausprobieren mit eigener Datenbank: `DocZilla --data ORDNER`.

Grundregel: Originale werden nur gelesen. Einzige Ausnahme ist `core/src/mover.rs`, aufgerufen nach Bestätigung. Auf ein anderes Laufwerk heißt: kopieren, Prüfsumme vergleichen, dann Original in den Papierkorb.

Die zentrale Ablage (`core/src/engine/filing.rs`, `ui/js/filing.js`) ist anfangs ausgeschaltet. Jede Bewegung steht vorher in der Tabelle `moves`, dadurch lässt sich ein Absturz beim nächsten Start klären und jede Datei zurücklegen. Regeln lösen nie eine Bewegung aus.

Rechnungsdaten liest `core/src/invoice.rs` aus dem erfassten Text, `core/src/engine/bills.rs` speichert sie und berechnet die Erinnerungen, `core/src/overview.rs` schreibt das PDF. Mitteilungen plant `app/src/remind.rs`, bei `--data` nur mit gesetzter Variable `DOCZILLA_MITTEILUNGEN`.

Abgewählte Dateitypen (`core/src/engine/types.rs`) behalten ihren Eintrag mit `files.missing = 3`. Sie werden weder gelesen noch gezeigt und kommen beim Anwählen samt Zuordnungen zurück.

Absender und Datum aller übrigen Dokumente liest `core/src/letter.rs`. Eigene Angaben stehen in `file_meta` und gehen vor, die Rangfolge steht in `core/src/engine/facts.rs`, ebenso eigene Felder und Verknüpfungen. PDF-Seiten stellt `core/src/pages.rs` neu zusammen, geschrieben wird nur in Dateien, die es noch nicht gibt. Beim Zusammenstellen entfallen Lesezeichen und eingebettete Anhänge, beim reinen Drehen bleiben sie.

## iPhone
Der Zugang ist anfangs ausgeschaltet und nutzt Port 47820, bei `--data` Port 47821. Er nimmt nur Verbindungen aus privaten Netzen an, auch über ein VPN, und nur über HTTPS. Safari gibt Kamera und Offline-Betrieb nur bei vertrauenswürdigem Zertifikat frei. Deshalb stellt jeder Mac ein eigenes Zertifikat aus, das nur für seinen Namen und seine privaten Adressen gilt. Der Schlüssel der ausstellenden Stelle wird sofort verworfen.

Koppeln geht mit einem Code, der zehn Minuten und für ein Gerät gilt und nach fünf Fehlversuchen verfällt. Vom Anmeldeschlüssel speichert der Mac nur die Prüfsumme. Ein gekoppeltes Gerät kann suchen, ansehen und neue Belege ablegen, sonst nichts. Pfade verlassen den Mac nicht. Neue Belege landen in `~/DocZilla-Eingang`.

Safari und das Symbol auf dem Home-Bildschirm teilen sich keine Anmeldung. Nach dem Koppeln trägt die Adresse deshalb kurz einen zweiten Code, den das Symbol beim ersten Öffnen einlöst.

## Updates

`scripts/build-mac.sh` legt jede Fassung als Archiv samt `aktuell.json` in `dist/bereit` ab (änderbar über `DOCZILLA_BEREIT`). Erst `scripts/veroeffentlichen.sh` stellt dieselben zwei Dateien als Release auf GitHub bereit und kopiert sie nach `dist/updates` (`DOCZILLA_UPDATES`). Die App sucht in beiden Quellen nach einer höheren Versionsnummer, prüft Prüfsumme, Kennung, Version und Signatur, sichert die Datenbank und tauscht das Paket in einem Schritt aus (`app/src/update.rs`).

Neue Version: Nummer in `app/tauri.conf.json` erhöhen und `NEUERUNGEN.md` ergänzen.

Solange das Repository öffentlich ist, brauchen Updates kein Konto. Bei einem privaten Repository braucht jeder Mac einmalig das Programm `gh` und `gh auth login`. Wer in dieses Repository schreiben darf, kann Updates ausliefern: Eine eigene Signatur mit Entwicklerzertifikat gibt es noch nicht.

## Apple Mail

DocZilla liest `~/Library/Mail` nur. macOS verlangt dafür den Festplattenvollzugriff.

## Lizenz

DocZilla steht unter der GNU General Public License, Version 3 (GPL-3.0), Wortlaut in [LICENSE](LICENSE). Mitgelieferte Bibliotheken in `ui/vendor` und die Schriften in `docs/schriften` behalten ihre eigenen Lizenzen.
