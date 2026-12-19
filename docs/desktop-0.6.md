# OpenDive 0.6.0 auf Windows 11 x64

## Praxistest am 19. Dezember 2026

Der Test verwendete den echten Windows-Editor und den Windows-Rechner. Die Testversion speiste eine synthetische deutsche Aufnahme in 40-ms-Blöcken in den lokalen Vosk-Decoder ein. Sie ersetzte dabei den Mikrofoneingang. Die erkannten Wörter, der Ablauf, die Fensterwechsel und die Eingaben liefen über die App. Die Sprachqualität mit einem konkreten Headset lässt sich damit nicht beurteilen.

**Auftrag** „Öffne den Editor und schreibe hallo welt und öffne den Rechner.“

- Eine ältere Instanz belegte beide Standardkombinationen. Strg + Alt + Umschalt + M startete und stoppte die Sitzung aus dem Rechner. Strg + Alt + Umschalt + D stellte die minimierte Leiste wieder her und zeigte Calculator als Ziel.
- Mit geöffnetem, minimiertem und vorher geschlossenem Editor wurde der Text jeweils im Dokument ausgelesen. In allen drei Fällen stand dort exakt „hallo welt“ und anschließend war der Rechner im Vordergrund. Für diese drei Schritte war keine Freigabe erforderlich.
- Ein früherer Durchlauf ergab „hallo tttt“. Seit der Korrektur sendet OpenDive einzelne Zeichen und prüft das Ergebnis über Windows UI Automation. Bei einer Abweichung stoppt es vor dem nächsten Schritt.
- Ein im Hintergrund ausgelöster Mikrofonklick erhielt nicht immer die Windows-Berechtigung zum Fokuswechsel. Bei ausbleibendem Fokus zeigt OpenDive an, welches Fenster du mit Alt + Tab aktivieren kannst. Der Test mit dem globalen Mikrofon-Hotkey gelang.
- 42 automatisierte Tests bestanden. Anbieterprofile werden mit lokalen Testservern geprüft. Die Ergebnisse belegen keine allgemeine Kompatibilität mit beliebigen Apps.

## Selbst testen

1. Stelle sicher, dass ein einzelner leerer Editor mit Einfügemarke und ein Rechner geöffnet sind. Arbeite ohne vertrauliche Dokumente. Die Testversion bedient echte Fenster.
2. Installiere bei einem frischen Checkout das Sprachpaket wie in der README beschrieben.
3. Baue mit `cargo build --release --locked --features desktop-test` und starte `target\release\opendive.exe`. Die Leiste zeigt „Testaufnahme“ an.
4. Aktiviere den Rechner und drücke die angezeigte Mikrofon-Kombination. Lass die Maus während der Ausführung ruhen. Prüfe nach der Antwort das Dokument und das aktive Fenster. Beende die Sitzung mit derselben Kombination.
5. Baue danach mit `cargo build --release --locked` wieder die reguläre Mikrofonversion.

Die Testdatei `tests/voice/order.pcm` enthält künstlich erzeugte Sprache (Piper, Thorsten Medium, Deutsch, 16 kHz, Mono, 16 Bit PCM, little-endian). Die reguläre EXE nutzt die Aufnahme nicht.
