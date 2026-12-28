# Image Smithy

**Viele Bilder auf einmal umwandeln, verkleinern und aufräumen.** Für macOS, Windows und Linux, auf Deutsch und Englisch.

[English](README.md) · Deutsch

![Image Smithy](assets/screenshot.webp)

## Was die App kann

- Liest PNG, JPEG, WebP, GIF, BMP, TIFF, ICO, DNG, HEIC und JPEG XL. Schreibt WebP, AVIF, JPEG, PNG und JPEG XL (Erweitert).
- Entfernt Ort, Kamera und andere Daten aus Fotos, wenn nichts anderes gewählt ist.
- Bringt Bilder unter eine Dateigröße oder eine längste Kante und findet fast gleiche Bilder.
- **Text kopieren** holt die Wörter aus einem Bild, bereit zum Einfügen: beim Bild in der Liste auf das Textsymbol klicken
  oder in Erweitert den Knopf über der Vorschau nehmen. Beim ersten Mal wird die Texterkennung geladen (10 MB).
- „Automatisch verbessern“ korrigiert flaue, dunkle oder farbstichige Bilder behutsam und lässt gute in Ruhe.
- Erweitert: Ansicht vorher/nachher, zuschneiden, drehen und gerade richten, Gesichter und Kennzeichen verdecken,
  Helligkeit, Kontrast, Weißabgleich und Schärfe, Wasserzeichen, Muster für Dateinamen und ein überwachter Ordner.

Originale werden nie überschrieben. Ergebnisse kommen in einen Ordner `img-forge-out` daneben oder in einen Ordner nach Wahl.

## Download

Die Datei für das eigene System steht unter [Neueste Version](https://github.com/JustSomeInu/image-smithy/releases/latest). Alles Nötige ist enthalten.

| System | Datei |
| --- | --- |
| macOS (Apple-Chip) | `Image-Smithy_<Version>_aarch64.dmg` |
| Windows (64 Bit) | `Image-Smithy_<Version>_x64-setup.exe` |
| Linux (64 Bit) | `Image-Smithy_<Version>_amd64.AppImage` |

Der [Smithy Hub](https://github.com/JustSomeInu/smithy-hub/releases/latest) installiert und aktualisiert alle Smithy-Apps an einem Ort.

Zum Prüfen eines Downloads `SHA256SUMS.txt` von derselben Seite daneben legen und
`sha256sum -c --ignore-missing SHA256SUMS.txt` ausführen (macOS: `shasum -a 256 -c --ignore-missing SHA256SUMS.txt`).
Unter Windows das Ergebnis von `Get-FileHash <Datei>` in PowerShell mit der Liste vergleichen.

### Erster Start

Die Apps sind nicht mit einem bezahlten Zertifikat signiert, deshalb warnen macOS und Windows einmal.

- **macOS:** Die App öffnen und die Warnung schließen. Dann unter **Systemeinstellungen → Datenschutz & Sicherheit**
  bis zum Hinweis auf Image Smithy blättern und **Dennoch öffnen** wählen.
- **Windows:** Erscheint SmartScreen, **Weitere Informationen** und dann **Trotzdem ausführen** wählen.
- **Linux:** Die `.AppImage` ausführbar machen (Dateieigenschaften oder `chmod +x`) und starten.

### Aktualisieren

Die neue Version über die alte installieren: die neue `-setup.exe` ausführen, die App in den Programmen ersetzen oder
die `.AppImage` austauschen. Einstellungen bleiben erhalten.

## So geht es

1. Bilder oder ganze Ordner hinzufügen: hineinziehen, die Knöpfe benutzen oder ein Bild aus der Zwischenablage einfügen.
2. Format und Qualität wählen oder eine Voreinstellung. **Höchstens** hält jedes Bild unter einer Größe in KB.
3. **Ort und Kamera entfernen** anlassen, wenn die Bilder weitergegeben werden.
4. Mit einem Klick auf den Zielpfad einen Ordner wählen, dann **Umwandeln** drücken.
5. **Senden an PDF Smithy** öffnet die umgewandelten Bilder dort als Seiten. Der Knopf erscheint bei JPEG und PNG, wenn PDF Smithy installiert ist und schon einmal geöffnet wurde.

**Duplikate** findet fast gleiche Fotos, damit überzählige wegbleiben können.

## Einstellungen erklärt

**Einfach** hat alles für eine schnelle Umwandlung. **Erweitert** zeigt das Bild vorher und nachher, mit allen feinen Einstellungen.

### Einfach

| Einstellung | Bedeutung |
| --- | --- |
| Voreinstellung | Fertige Einstellungen: **Fürs Web**, **Möglichst klein**, **Social/E-Mail 1080p**, **PNG verlustfrei verkleinern** und **Nur Metadaten entfernen**. Eigene lassen sich speichern. |
| Format | **WebP** (anfangs) ist klein und öffnet in allen aktuellen Browsern. **AVIF** ist kleiner und langsamer. **JPEG** öffnet überall. **PNG** verliert nichts und passt zu Zeichnungen und Screenshots. **Original** behält das Format jeder Datei. |
| Qualität | **Web** (75), **Mittel** (82), **Hoch** (92) oder eine Zahl bis 100. Niedriger heißt kleiner. **Verlustfrei** ändert kein Pixel. |
| Höchstens … KB | Senkt die Qualität jedes Bildes, bis es klein genug ist. Leer heißt aus. |
| Maximale Größe | Die längste Kante in Pixeln. Kleinere Bilder werden dabei nie vergrößert. |
| Ort und Kamera entfernen | Entfernt Ort, Datum, Kamera und Ähnliches. Anfangs an. |
| Automatisch verbessern | Korrigiert flaue, dunkle oder farbstichige Bilder behutsam. Anfangs aus. |
| Original behalten, wenn kleiner | Wäre die umgewandelte Datei größer, wird stattdessen das Original kopiert. Anfangs an. |

### Duplikate

**Streng** findet nur Kopien, die gleich aussehen, **Normal** auch stärker komprimierte oder leicht veränderte,
**Locker** auch stärkere Bearbeitungen. Bilder verschwinden nur aus der Liste, gelöscht wird nichts.

### Erweitert: ein Bild

| Einstellung | Bedeutung |
| --- | --- |
| Ausschnitt | Freie Form, ein Seitenverhältnis wie 16:9 oder genaue Pixel. |
| Drehen, spiegeln, Gerade richten | Um 90° drehen, spiegeln oder ein schiefes Foto um bis zu 15° ausrichten. |
| Verdecken | Felder über Gesichter, Kennzeichen oder Text: **Verpixeln**, **Unscharf** oder **Schwarz**. Für Text ist Schwarz am sichersten. |
| Übertragen | Gibt Ausschnitt, Drehung, Farben oder verdeckte Stellen an andere Bilder weiter. |

### Erweitert: Bereiche

| Einstellung | Bedeutung |
| --- | --- |
| Pixel neu komprimieren | Für das Format Original. Ausgeschaltet werden nur die Metadaten neu geschrieben, das Bild bleibt, wie es ist. |
| AVIF-Tempo, AVIF-Farbtiefe | Langsamer ergibt kleinere Dateien. **10 Bit** macht Farbverläufe weicher. |
| JPEG-Farbunterabtastung | **4:2:0** (anfangs) ist am kleinsten, **4:4:4** hält feine farbige Details scharf. |
| Progressiv | JPEGs erscheinen beim Laden erst grob und werden dann schärfer. |
| PNG-Optimierung | Von **0** (schnell) bis **6** (am kleinsten). Das Bild bleibt gleich. |
| WebP-Modus | **Verlustbehaftet** ist klein, **Verlustfrei** ändert nichts. |
| JXL | JPEG XL: klein und gut, aber noch öffnen es wenige Programme. |
| Bildgröße | Nach längster Kante, nach Breite und Höhe oder in Prozent. **Vergrößern** erlaubt auch größere Ergebnisse. |
| Skalierungsfilter | Wie Pixel umgerechnet werden. **Lanczos3** ist am schärfsten, **Nearest** passt zu Pixelgrafik. |
| Anpassen | Helligkeit, Kontrast, Wärme, Tönung und Schärfe, für alle Bilder oder **Nur dieses**. Ein Doppelklick setzt einen Regler zurück. |
| Wasserzeichen | Text oder ein PNG-Logo auf jedem Bild, mit Ort, Größe, Deckkraft und Rand. |
| Umgang mit Metadaten | **Alle entfernen** oder **Nur GPS**, um die Kameradaten zu behalten. **ICC-Farbprofil behalten** hält Farben richtig und ist anfangs an. |
| Vorlage für Dateinamen | Baut Namen aus `{name}`, `{ext}` (alte Dateiart), `{w}` und `{h}` (Größe), `{q}` (Qualität) und `{index}` (Nummer). |
| Wenn die Datei schon existiert | **Name_1** hängt eine Zahl an, **Auslassen** überspringt sie, **Ersetzen** überschreibt ein früheres Ergebnis. Originale werden nie überschrieben. |
| Ordner überwachen | Wandelt neue Bilder in einem Ordner mit den jetzigen Einstellungen um. |
| Wenn fertig | Einen Ton abspielen, den Ordner öffnen oder den Computer in den Ruhezustand versetzen. Anfangs alles aus. |
| Updates | **Neue Versionen melden** ist anfangs aus. |

## Datenschutz

Alles geschieht auf dem Computer, nichts wird hochgeladen. Die Texterkennung für **Text kopieren** wird einmal geladen,
nach einer Rückfrage. Ist **Neue Versionen melden** an (anfangs aus), fragt die
App GitHub einmal pro Start, ob es eine gibt.

## Lizenz

Copyright © 2026 JustSomeInu. Freie Software unter der [GNU General Public License](LICENSE), Version 3 oder neuer,
ohne jede Gewährleistung. Hinweise für Entwickler und zu enthaltenen Teilen anderer stehen in der [englischen Fassung](README.md).
