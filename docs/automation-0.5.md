# Testprotokoll · OpenDive 0.5.0 · Windows x64

## Geprüft am 19.12.2026

- Release-Build mit Cargo.lock, Formatprüfung, Clippy mit Warnungen als Fehler und 40 Rust-Tests. Der Layout-Test zeichnet Startleiste, Einstellungen, Live-Transkript und längere Antwort. Die Einstellung für Sprachausgabe wurde mit einer eigenen temporären Datei geprüft. Bei fehlender oder ungültiger Einstellung gilt „Nur Text“.
- Die sieben Anbieterprofile wurden mit lokalen HTTP-Testservern geprüft. Die Fälle umfassen normale Antworten, fragmentierte Streams und die Übersetzung eines sprachlichen Ziels in einen Plan. Fehlerhafte Pläne und zusätzliche App-IDs wurden abgelehnt. Kein Live-Test mit einem kostenpflichtigen Anbieter.
- Getestet wurden 15 synthetisch gesprochene deutsche Mehrschrittbeispiele mit einer Piper-Teststimme. Teilweise wurden Befehle und App-Namen falsch erkannt. Darunter waren „Dieter“ statt „Editor“ sowie unvollständige Fensterwechsel. Die Erkennung ist keine Sprecherprüfung. Bei kritischen Inhalten den manuellen Modus verwenden.
- Ein separater Test speiste den Satz „Öffne den Editor und schreibe Hallo Welt und öffne den Rechner und klicke auf Einstellungen“ in den lokalen Decoder. Nach 13 Zwischenergebnissen entstand ein Plan mit vier Schritten. Zwei eigene Testprozesse wurden über Fenster und Prozess-ID erkannt. Der erste prüfte den Inhalt seines eigenen EDIT-Feldes, der zweite die UI-Automation-Suche und genau ein Klickereignis an seiner Schaltfläche. Keine Bestätigung. Der Test ordnet die App-Namen den beiden Prozess-IDs zu. Die Eingaben erfolgen in den Testprozessen über EM_REPLACESEL und BM_CLICK. Dieser Test prüft weder den echten Vordergrundwechsel noch SendInput in Editor oder Rechner.
- Die lokale Windows-Sprachsynthese erzeugte WAV-Audio aus einem deutschen Testsatz. Auf dem Testsystem waren englische Stimmen verfügbar. Aussprache und Lautsprecherwiedergabe wurden nicht beurteilt.
- Die Testumgebung verweigerte globale Hotkeys und den Vordergrundfokus eines separaten Fensters. Der Bildmodus war in derselben Umgebung nicht verfügbar. Die komplette interaktive Bedienung fremder Apps bleibt ungeprüft.

## Eigene Prüfung im entpackten Verzeichnis

```powershell
.\opendive.exe --smoke | Out-Null
.\latency.exe mic
.\latency.exe speaker
.\latency.exe shortcuts
.\latency.exe offline 30
.\latency.exe reuse
```

Der Mikrofontest liest kurz vom Windows-Standardgerät. Der Stimmentest erzeugt die Audiodaten nur im Speicher. Für eigene Teststimmen erwartet der folgende Befehl eine Datei mit dem oben genannten Vier-Schritt-Auftrag als 16-kHz-Mono-PCM, signed 16 Bit little endian, ohne Header und mit etwa 1,6 Sekunden Stille am Ende. Die synthetische Teststimme ist nicht enthalten.

```powershell
.\latency.exe flow-fixture .\auftrag.pcm
```

Für den manuellen Test auf einem normalen Windows-Desktop nur ein leeres Editorfenster und einen Rechner öffnen. Im Modus Automatik den obigen Auftrag sprechen. Nach dem Wechsel in den Rechner den angezeigten Fortschritt und den Editorinhalt prüfen. Je nach Windows-Version und Beschriftung der Rechner-Schaltfläche kann eine Freigabe erforderlich sein. Anschließend den Test mit mehreren passenden Fenstern und mit einer Mausbewegung wiederholen. Die verbleibenden Aktionen sollen ausbleiben.
