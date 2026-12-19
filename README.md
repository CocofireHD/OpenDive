# OpenDive

**Sprachsteuerung für Windows 11 x64 · Rust · MIT · Version 0.6.0**

> „Öffne den Editor und schreibe Hallo Welt und öffne den Rechner.“

Ein gesprochener Auftrag kann mehrere Schritte in verschiedenen Apps enthalten. OpenDive antwortet standardmäßig auf dem Bildschirm. Die deutsche Spracherkennung und die optionale Sprachausgabe laufen lokal. **Windows lokal** arbeitet ohne Chatkonto oder Codex.

## Erster Start

1. Beende ältere OpenDive-Versionen. Entpacke das fertige Windows-Paket vollständig und starte **opendive.exe**. Lass **speech** neben der EXE. Beim Download über GitHub **Code → Download ZIP** erhältst du den Quellcode. Dafür gilt die [Bauanleitung](#aus-dem-quellcode-bauen).
2. Wähle **Windows lokal** und **Automatik**. Beides ist beim Start voreingestellt. Für den ersten Versuch eignet sich ein leerer Windows-Editor ohne markierten Text.
3. Drücke **Strg + Alt + M** oder klicke auf das Mikrofon. Nenne die App im Auftrag oder starte per Hotkey aus dem gewünschten Fenster. Ohne eindeutiges Ausgangsfenster wartet die Automatik auf einen App-Namen.
4. Warte auf **Hört zu** und sage in einem Satz „Öffne den Editor und schreibe Hallo Welt und öffne den Rechner“. Halte die Maus während der Ausführung still. Die Leiste zeigt den erkannten Satz und den Fortschritt. Der Editor kann bereits geöffnete Dokumente wiederherstellen. Der Text wird an der vorhandenen Einfügemarke eingefügt.
5. Mit **„Abbrechen“** verwirfst du die restlichen Schritte. **„Stopp“**, das Quadrat oder erneutes **Strg + Alt + M** beenden die Sitzung. Bereits ausgeführte Eingaben bleiben erhalten. Warte auf **Hört zu**, bevor du den nächsten Auftrag sagst.

### Wenn eine Tastenkombination belegt ist

Unter dem Zahnrad stehen die tatsächlich registrierten Tasten für Mikrofon und Leiste. Bei einem Konflikt versucht OpenDive für **Strg + Alt + M** und **Strg + Alt + D** jeweils zusätzlich **Umschalt**. Das Mikrofon startest und stoppst du mit derselben Kombination. Bei gesperrten globalen Tasten nutze das Mikrofon und das Stoppsymbol in der Leiste.

OpenDive stellt minimierte Fenster wieder her und wartet auf einen stabilen Fokus. Bei einem Diktat prüft es vor dem nächsten Schritt den Text unmittelbar vor der Einfügemarke. Wenn die App diesen Vergleich nicht unterstützt oder der Text abweicht, bleibt die Eingabe stehen und die restlichen Schritte entfallen.

## Antworten und Einstellungen

**Zahnrad → Antworten → Nur Text** ist der Standard. Wähle **Text und Sprachausgabe**, um fertige Antworten zusätzlich vorlesen zu lassen. Die Wahl wird in %LOCALAPPDATA%\OpenDive\voice-replies.txt gespeichert. OpenDive bevorzugt eine installierte deutsche Windows-Stimme. Sonst verwendet es die Windows-Standardstimme. Während der Wiedergabe einer Sprachantwort pausiert das Mikrofon. Zum Stoppen bleibt die Schaltfläche verfügbar.

Wenn das Mikrofon stumm bleibt, überprüfe in Windows **Einstellungen → System → Sound → Eingabe** sowie **Datenschutz und Sicherheit → Mikrofon → Desktop-Apps**. Verwende eine ruhige Umgebung. Auch andere Personen oder Lautsprecher können hörbare Aufträge geben. Nach zehn Minuten endet die Sprachsitzung.

## Was selbstständig funktioniert

| Beispiel | Ablauf |
| --- | --- |
| „Wechsle zu Firefox und scrolle nach unten“ | Aktiviert das eindeutig zugeordnete offene Fenster und scrollt. |
| „Öffne den Editor und schreibe hallo welt“ | Startet oder aktiviert den Editor. Bei passendem Feld und leerer Auswahl wird der erkannte Wortlaut eingefügt. |
| „Klicke auf Einstellungen“ | Ein eindeutig erkanntes Navigationselement kann direkt angeklickt werden. |
| „Fasse den Text zusammen und schreibe die Zusammenfassung in den Editor“ | Mit Chatmodell wird das aktuelle Fenster ausgewertet. Das kurze Ergebnis wird als Text an den Editor übergeben. |
| „Mach aus dem Artikel in Firefox eine kurze Notiz im Editor“ | Mit Chatmodell kann OpenDive aus dem frei formulierten Ziel einen Ablauf für die genannten Apps planen. Firefox muss geöffnet sein. |

**Automatik** gilt für Sprache. Der lokale Ablauf unterstützt bis zu zehn Teilschritte. Editor, Rechner und Paint kann OpenDive selbst starten. Andere Apps müssen laufen und ein eindeutig zuordenbares Fenster haben. Bei mehreren passenden Fenstern stoppt der Auftrag. Verweigert Windows den Fokuswechsel, aktiviere die angezeigte App binnen acht Sekunden mit **Alt + Tab**. Unerwartete Fensterwechsel oder Mausbewegungen unterbrechen die Arbeit.

Automatisch freigegeben werden Scrollen, geprüfte kurze Diktate und eine begrenzte Liste eindeutig benannter Navigationselemente, etwa Hilfe, Einstellungen und Suche. OpenDive prüft dabei den Windows-Bedienelementtyp und die Position. Reine Bildkoordinaten, unklare Aktionen und andere Klicks benötigen eine Vorschau mit **„Bestätigen“** oder **„Abbrechen“**. Eine Freigabe läuft nach 15 Sekunden ab. Eine sichere Einschätzung aller Auswirkungen beliebiger Apps ist nicht möglich.

Im Modus **Manuell** wird jede Eingabe bestätigt. **Nur zeigen** lässt keine Eingaben zu. Getippte Aufträge mit **Enter** bleiben im einzelnen Fenster und benötigen für Eingaben **F8**. **Strg + Alt + D** ruft die Leiste auf. **Esc** stoppt die Sitzung. Globale Tastenkombinationen sind nur verfügbar, wenn Windows sie freigibt.

## Anbieter und Kosten

Klicke auf **Windows lokal**, um das Profil zu wechseln. Die Modell-ID ist editierbar. Prüfe, welche Modelle dein Server anbietet. Ein eingegebener Schlüssel bleibt im Arbeitsspeicher der App. Die App schreibt ihn nicht in die Projektdateien. Beim Wechsel der eigenen URL wird der manuell eingegebene Schlüssel entfernt.

| Profil | Einrichtung |
| --- | --- |
| Windows lokal | Windows UI Automation und Windows-Texterkennung. Keine Modellanfrage. |
| Ollama + OCR | Semantische Suche per Text oder Sprache, nur zum Markieren. Verwendet standardmäßig nomic-embed-text auf Port 11434. Mit OPENDIVE_EMBED_MODEL und OPENDIVE_EMBED_PORT einstellbar. |
| Ollama | Lokaler Chatserver auf Port 11434. Modell-ID eines installierten Modells eintragen. |
| Local API / LM Studio | Lokalen Chat-Completions-Server starten, Modell laden und dessen ID eintragen. Standardport 1234, einstellbar mit OPENDIVE_PORT. |
| OpenAI | Responses API. Schlüssel im Feld oder OPENAI_API_KEY. |
| Gemini | Chat-Completions-Schnittstelle. Schlüssel im Feld oder GEMINI_API_KEY. |
| Claude | Messages API. Schlüssel im Feld oder ANTHROPIC_API_KEY. |
| OpenRouter | Schlüssel im Feld oder OPENROUTER_API_KEY. Vollständigen Modellnamen einschließlich Anbieter benutzen. |
| Eigene API | Zuerst Basis-URL, dann Modell-ID und bei Bedarf Bearer-Key eintragen. Die Schnittstelle muss OpenAI Chat Completions und JSON-Textantworten unterstützen. |

**Nur Text (OCR)** ist die Voreinstellung für Chatmodelle. Bei Bedarf erhält der Anbieter den Auftrag, bis zu 96 erkannte Textzeilen mit IDs und den bisherigen Aktionsverlauf der Aufgabe. Ein Modell darf eine ID auswählen oder antworten. OpenDive bestimmt die Position lokal. Bei **Fensterbild** geht stattdessen ein PNG des ausgewählten Fensters mit maximal 1024 Pixeln an der langen Kante an ein bildfähiges Modell. Diese Option benötigt Windows Graphics Capture und D3D11.

Die App überträgt kein Mikrofon-Audio an Modellanbieter. Für die zusätzliche Ablaufplanung werden nur der erkannte Auftrag und darin genannte unterstützte App-IDs gesendet. Ein erfolgreicher Plan darf maximal sechs Schritte enthalten. Bei der Bearbeitung einzelner Schritte können die Fenster der genannten Apps wie oben beschrieben ausgelesen werden. Schalte für vollständig lokale Befehle auf **Windows lokal**.

Die Standardoption **1 Schritt** begrenzt die Modellbearbeitung einer Einzelaufgabe. Mit **Max. 6 Schritte** kann bei einer einzelnen Modellaufgabe nach einer Eingabe erneut angefragt werden. Ein zusammengesetzter Sprachauftrag kann mehrere Aufgaben enthalten. Pro Sprachsitzung stehen mit Chatprofil sechs Planungs- oder Aufgabenstarts zur Verfügung. Auch lokal erledigte Teilaufgaben mit aktivem Modellprofil zählen mit. Ein Start ist keine Kostenobergrenze für den Anbieter. Für OCR- und Bildanfragen gilt die jeweils gewählte Einstellung. Es gibt keinen automatischen Anbieterwechsel.

Die eigene API akzeptiert HTTPS und für localhost, 127.0.0.1 oder [::1] auch HTTP. Beispiel für PowerShell im entpackten Ordner mit einem lokalen, bereits gestarteten Server

```powershell
$env:OPENDIVE_BASE_URL = 'http://127.0.0.1:1234/v1'
$env:OPENDIVE_MODEL = 'hier-die-geladene-modell-id-eintragen'
.\opendive.exe
```

Danach **Eigene API** wählen. Ein optionaler OPENDIVE_API_KEY wird nur bei unveränderter OPENDIVE_BASE_URL übernommen. OpenDive ergänzt /chat/completions, bei einer reinen Serveradresse /v1/chat/completions. Benutzerinformationen und Query-Parameter in der URL sind gesperrt. Abweichende Authentifizierung oder andere API-Formate benötigen einen eigenen Adapter in src/model.rs.

## Grenzen und Datenschutz

- Keine vertraulichen Fenster auswählen. Auch erkannter Text kann private Daten enthalten. Lokale Server können Anfragen weiterleiten. Abbruch kann bereits übermittelte Daten und Kosten nicht zurückholen.
- Die OCR-Aufnahme lässt das Ziel seinen eigenen Clientbereich rendern. Manche Apps liefern dabei keine brauchbaren Pixel. Bei gesperrter Bildaufnahme gibt es keinen Desktop-Fallback. Nutze ein normales, nicht erhöhtes Fenster.
- Jede Aktion kann echte Auswirkungen haben. Die Prüfungen auf Fokus, Position und veränderte Ziele sind keine Garantie. Ein Klick kann im Zielprogramm unmittelbar eine Änderung auslösen. Keine Passwörter, Zahlungen, Systembefehle oder Löschvorgänge damit ausführen.
- OpenDive ist ein unabhängiger, unsignierter Windows-Prototyp. Die Erkennung ist fehlbar. Das einzelne Wort „Shop“ wird vorsichtshalber wie „Stopp“ behandelt. Überprüfe vor dem Bestätigen auch den eingeblendeten Text. Die App führt keine Shell-Befehle aus. Diktat und Textübernahme sind auf eine Zeile und 160 UTF-16-Einheiten beschränkt.

## Aus dem Quellcode bauen

Benötigt werden Windows 11 x64, Rust mit MSVC-Toolchain und Edition 2024, Visual Studio C++ Build Tools und Windows SDK. Im ZIP sind der Quellcode und das deutsche Sprachpaket bereits enthalten. Ein reiner Quellcode-Checkout benötigt einmalig **Get-Speech.ps1** für die Vosk-Bibliotheken und das Sprachmodell. Beide Downloads werden vor dem Entpacken mit fest hinterlegten SHA-256-Werten geprüft.

```powershell
if (-not (Test-Path .\speech)) { .\Get-Speech.ps1 }
cargo build --release --locked
cargo test --release --locked
cargo clippy --all-targets --locked -- -D warnings
.\target\release\opendive.exe
```

Der optionale Helfer Start-Opendive.ps1 startet für die semantische Suche ein eigenes lokales Ollama mit vorhandenen GGUF-Gewichten. Chat- und Embedding-Modelle sind separat einzurichten. Die [Praxistests](docs/desktop-0.6.md) beschreiben den Ablauf in Editor und Rechner. Ältere Messungen in docs beziehen sich auf frühere Versionen.

## Lizenz

OpenDive steht unter der MIT-Lizenz in LICENSE. Für die Abhängigkeiten und das Sprachmodell gelten gesonderte Lizenzen. Siehe THIRD-PARTY-NOTICES.txt im Windows-Paket und COPYING im Modellordner.
