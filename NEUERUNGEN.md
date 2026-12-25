# Neuerungen

## 0.7.0
- Dateitypen abwählen, ganze Arten wie Video oder einzelne Endungen wie .psd: unter Einstellungen, Dateitypen oder im Kontextmenü einer Datei. Abgewählte Dateien erscheinen nirgends mehr, bleiben aber unverändert an ihrem Ort. Tags, Kategorien und Notizen kommen beim Anwählen zurück
- Behoben: Verschwand eine Datei, die nur ein eigenes Feld oder eine Verknüpfung hatte, gingen diese Angaben verloren

## 0.6.1
- Behoben: Im Dialog „Steuerjahr auswerten“ waren die Knöpfe für Kategorien und Tags nicht zu sehen
- Verständlichere Meldung, wenn GitHub beim Suchen nach Updates nicht erreichbar ist

## 0.6.0
- DocZilla fürs iPhone, ohne App Store: Der Mac stellt eine eigene Oberfläche im Heimnetz bereit, die sich als Symbol auf den Home-Bildschirm legen lässt. Anfangs ausgeschaltet, zu finden unter Einstellungen, iPhone
- Belege scannen: Blatt erkennen, zuschneiden, geradeziehen und aufhellen, mehrere Seiten in ein PDF. Die Texterkennung läuft danach auf dem Mac
- Fertige Scans und Fotos aus „Dateien“ oder der Mediathek an den Mac schicken, auch mehrere auf einmal. Ist der Mac nicht erreichbar, warten sie auf dem iPhone
- Dokumente auf dem iPhone suchen und ansehen, auch Rechnungen, Fristen, Kategorien und Tags
- Verschlüsselte Verbindung, Kopplung per QR-Code, Geräte jederzeit entfernbar
- Behoben: Beim gleichzeitigen Einlesen und Bearbeiten konnte „database is locked“ erscheinen

## 0.5.1
- Steht im Dateinamen nur ein Jahr, zum Beispiel „Quittung 2025“, ordnen Jahresfilter und Suche das Dokument diesem Jahr zu
- Neue Fassungen werden erst nach der Veröffentlichung als Update angeboten, nicht schon nach dem Bauen

## 0.5.0
- Absender und Dokumentdatum für alle Dokumente, erkannt aus Text, E-Mail oder Dateiname und von Hand änderbar. Neue Filter „Absender“ und „Jahr“, Suche mit `absender:krankenkasse jahr:2025`
- Eigene Felder wie Vertragsnummer oder Garantie bis, auch in Suche, Sortierung, Regeln und CSV-Export
- Dokumente miteinander verknüpfen, zum Beispiel Vertrag, Rechnung und Kündigung
- Ähnliche Dokumente in den Eigenschaften
- PDF-Seiten ordnen, drehen, trennen und zusammenfügen. Es entsteht immer eine neue Datei, Originale bleiben unverändert

## 0.4.0
- Rechnungsdaten: Absender, Datum, Nummer und Betrag werden aus Dateien und allen E-Mails in Apple Mail gelesen, auch wenn die Rechnung nur im Text der E-Mail steht. Alles bleibt auf diesem Mac und lässt sich von Hand berichtigen
- Neuer Bereich „Rechnungen“ mit Summe, Suche nach `absender:` und `betrag:>100`, Regeln nach Absender und Betrag
- Steuerjahr auswerten: Übersicht als PDF mit Summen je Kategorie. Das ZIP enthält jetzt auch Beträge und das PDF. Doppelte Rechnungen sind abgewählt
- Mitteilungen zu Fristen, auch wenn DocZilla nicht läuft
- Zentrale Ablage: andere Laufwerke, E-Mail-Anhänge, Alias am alten Ort, Hinweis auf Dubletten, Umlagern bei geänderter Kategorie
- Regeln können Dateien für die Ablage vorschlagen. Bewegt wird weiterhin nur nach deiner Bestätigung

## 0.3.2
- Vorschaubilder für jedes Dateiformat in der Galerie: Seite, Cover oder Bild der Datei, sonst ein Auszug aus dem Inhalt. Nur was sich nicht lesen lässt, bekommt ein Blatt mit seiner Endung.

## 0.3.1
- Neues Icon „Dokument mit Biss“ für App und Menüleiste
- Steuerexport: Umlaute in Dateinamen stimmen im ZIP jetzt auch auf anderen Systemen

## 0.3.0
- Apple Mail: E-Mails mit Anhang erscheinen direkt aus dem Postfach, nur lesend
- Vorschläge für Kategorie und Tags, gelernt aus deiner Ordnung und nur auf diesem Mac
- Steuerexport: Belege eines Jahres als ZIP mit Übersichtstabelle
- Updates kommen auch von GitHub
- Symbol in der Menüleiste mit Suche, Updates und Einstellungen, abschaltbar
- Das Fenster zu schließen beendet DocZilla nicht mehr. Ein Klick auf das Symbol in Dock oder Menüleiste holt es zurück

## 0.2.0
- Zentrale Ablage, auf Wunsch einschaltbar: Originale nach Vorschau und Bestätigung in einen Ordner verschieben und wieder zurücklegen
- Texterkennung für gescannte PDFs, Fotos von Belegen und gescannte E-Mail-Anhänge
- Updates werden gemeldet und per Klick installiert
- Vorschaubilder blockieren nicht mehr
- „Original verschieben“ behält Dateien auch außerhalb der Speicherorte im Blick

## 0.1.0
- Erste Fassung
