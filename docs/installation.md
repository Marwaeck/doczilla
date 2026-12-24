---
title: Installation
description: DocZilla laden, trotz Warnung von macOS öffnen und die nötigen Rechte vergeben.
permalink: /installation/
---
{% assign app = site.data.app %}
DocZilla läuft auf Macs mit Apple-Chip (M1 oder neuer) ab macOS {{ app.macos }}. Auf Macs mit Intel-Prozessor startet die App nicht.

[DocZilla {{ app.version }} laden]({{ site.repo }}/releases/download/v{{ app.version }}/{{ app.datei }}){: .knopf}

## macOS wird dich warnen

DocZilla ist nicht bei Apple angemeldet. Dafür wäre ein kostenpflichtiges Entwicklerkonto nötig. macOS kann deshalb nicht prüfen, von wem die App stammt, und meldet beim ersten Öffnen, dass sie nicht überprüft werden konnte. Diese Warnung ist berechtigt: Öffne DocZilla nur, wenn du die Datei von dieser Seite oder direkt von GitHub geladen hast.

## So geht es

1. Öffne die geladene Datei per Doppelklick, falls Safari sie nicht schon entpackt hat. Zum Vorschein kommt **DocZilla**.
2. Ziehe DocZilla in den Ordner **Programme**.
3. Öffne DocZilla. macOS zeigt die Warnung. Klicke auf **Fertig**, nicht auf „In den Papierkorb“.
4. Öffne die **Systemeinstellungen**, dann **Datenschutz & Sicherheit**. Scrolle nach unten bis zum Hinweis auf DocZilla und klicke auf **Dennoch öffnen**.
5. Bestätige noch einmal mit **Öffnen**. Ab jetzt startet DocZilla ganz normal.

Apple beschreibt den Weg unter [Apps sicher auf dem Mac öffnen](https://support.apple.com/de-de/102445).

## Welche Rechte DocZilla braucht

**Ordner.** Beim Hinzufügen von Dokumente, Schreibtisch oder Downloads fragt macOS, ob DocZilla darauf zugreifen darf. Ohne diese Erlaubnis bleibt der Ordner leer.

**Apple Mail.** Nur wenn du dein Postfach einbinden willst, braucht DocZilla den Festplattenvollzugriff. Die App führt dich zur richtigen Stelle in den Systemeinstellungen.

Nach einem Update kann macOS erneut nach diesen Rechten fragen.

## Datei prüfen

Wer sichergehen will, vergleicht die Prüfsumme. Im Terminal:

```
shasum -a 256 ~/Downloads/{{ app.datei }}
```

Für Version {{ app.version }} muss herauskommen:

```
{{ app.sha256 }}
```

Entpackt Safari die Datei von selbst, liegt das Original danach im Papierkorb.

## Updates

DocZilla meldet neue Versionen und installiert sie nach deinem Klick. Vorher prüft die App die Prüfsumme und sichert ihre Datenbank.

## Wieder entfernen

Lege DocZilla aus dem Ordner Programme in den Papierkorb. Kategorien, Tags und Regeln liegen in `~/Library/Application Support/de.doczilla.app`, dieser Ordner kann ebenfalls weg. Deine Dokumente sind davon nicht betroffen.
