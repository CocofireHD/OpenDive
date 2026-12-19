# OpenDive 0.4.0 · Prüfbericht vom 19.12.2026

## Was geprüft wurde

- 32 Rust-Tests bestanden. Der Layout-Test lief mit OPENDIVE_LAYOUT_TEST=1. Die kompakte Startleiste, der Hörmodus und die Anbieterfelder wurden als Fenster gerendert. Release-Build, Clippy mit Warnungen als Fehler, Formatprüfung und der Starttest waren erfolgreich.
- Live-Mikrofon und lokaler Decoder wurden zusammen gestartet. Der Decoder war bei einer Messung nach 584 ms bereit. Die ersten zehn 40-ms-Audioblöcke kamen in 647 ms an. Der Test speichert kein Mikrofon-Audio und gibt keine Transkripte aus.
- Separat wurden 14 synthetische deutsche Äußerungen mit Piper (Thorsten medium) als 16-kHz-Mono-PCM eingespeist. 13 stimmten im Wortlaut nach Kleinschreibung. „Stopp“ wurde als „Shop“ erkannt. Beide Einzelwörter schalten daher das Mikrofon aus. Die kleine Stichprobe erlaubt keine Aussage zur Genauigkeit bei menschlichen Stimmen, Dialekten oder Nebengeräuschen.
- „Klicke auf Einstellungen“ erzeugte drei Zwischenstände. UI Automation fand die Schaltfläche im eigenen Testfenster. Erst ein getrenntes „Bestätigen“ mit einem Zwischenstand führte zu genau einem Klickereignis. Dieser Test prüft den Decoder, die Befehlsauswertung, den Freigabezeitpunkt und das unveränderte Ziel. Er verwendet BM_CLICK für eine Schaltfläche im eigenen Prozess. Er prüft keinen systemweiten SendInput-Aufruf.
- Die sieben Chatprofile wurden mit lokalen HTTP-Testservern und fragmentierten Streams geprüft. Der Server wartet auf die Verarbeitung der ersten Textausgabe, bevor er die Antwort abschließt. Abgebrochene und mehrdeutige Aktionen werden abgelehnt. Keine Abfrage eines kostenpflichtigen Dienstes.
- Die erste Aufnahmemethode lieferte gelegentlich ein leeres oder abweichendes Bild. OpenDive fordert jetzt zuerst das normale Client-Rendering an und wiederholt nur eine leere Aufnahme mit der erweiterten Option. Bei Zieländerungen wird weiterhin abgebrochen. Drei abschließende Durchläufe zu je 120 neu angeordneten Beschriftungen ergaben jeweils 120 Treffer. Median 23,45 / 23,44 / 23,39 ms vom Neuzeichnen zur lokalen Vorschau, ohne Spracherkennung, Netzwerk oder Bestätigung. Siehe ocr-0.4.txt. Bei unverändertem Fenster lag der Median für die Wiederverwendung des Texts bei 1,32 ms (30 Versuche). Eine Änderung löste die Texterkennung erneut aus.
- Windows verweigerte in der Testumgebung globale Tastenkombinationen und Windows Graphics Capture. Das separate Prozessfenster konnte keinen Vordergrundfokus erhalten. Eingaben in fremden Anwendungen, Bildmodus und die Kombination aus menschlicher Sprache und externem Anbieter bleiben ungeprüft.

## Tests aus dem entpackten Hauptordner

```powershell
.\opendive.exe --smoke | Out-Null
.\latency.exe mic
.\latency.exe offline 120
.\latency.exe reuse
.\latency.exe shortcuts
```

Der Mikrofontest öffnet kurz das Windows-Standardgerät. Für eigene Testaufnahmen verwende headerloses PCM, 16 kHz, ein Kanal, 16 Bit signed little endian und etwa 1,6 Sekunden Stille am Ende jedes Satzes. Die Teststimmen sind im Paket nicht enthalten.

```powershell
.\latency.exe replay .\auftrag.pcm .\freigabe.pcm
.\latency.exe voice-fixture .\auftrag.pcm .\freigabe.pcm
```

Für den zweiten Test müssen die beiden Dateien genau den oben genannten Auftrag und danach die Freigabe enthalten.
