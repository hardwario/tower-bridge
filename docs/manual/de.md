# TOWER Bridge Handbuch

TOWER Bridge zeigt die Messwerte des HARDWARIO TOWER Climate Module und der TOWER Sensor-Tags an, die über das TOWER Bridge Module angeschlossen sind, speichert ihren Verlauf und schaltet das TOWER Relay Module. Dieses Handbuch beschreibt Version {version}.

## Einführung {#introduction}

Sie benötigen:

- **TOWER Bridge Module**, per USB mit dem Computer verbunden.
- **TOWER Climate Module** (Revision R1 oder R2) für Temperatur, relative Luftfeuchtigkeit, Beleuchtungsstärke und Luftdruck.
- Optional TOWER Sensor-Tags, allein oder neben dem Climate Module:
  - **TOWER Humidity Tag** (mit dem Chip HTS221, HDC2080, SHT20 oder SHT30, den die App hinter seinem Namen zeigt)
  - **TOWER Temperature Tag**
  - **TOWER Lux Meter Tag**
  - **TOWER Barometer Tag**
- Optional ein **TOWER Relay Module**, ein bistabiles Relais, das Sie aus der App schalten.
- Optional ein **TOWER NFC Tag**, der einem Telefon, das ihn berührt, eine Webadresse Ihrer Wahl übergibt.
- Optional ein **TOWER CO2 Module** (Kohlendioxid), ein **TOWER VOC-LP Tag** oder **TOWER VOC Tag** (flüchtige organische Verbindungen) und ein **TOWER GPS Module** (Position).

Die App läuft in der Menüleiste (macOS) oder im Infobereich der Taskleiste (Windows, Linux). Sie misst auch bei geschlossenem Fenster weiter.

## Erste Schritte {#getting-started}

### Installation {#install}

- **macOS:** Öffnen Sie die DMG-Datei und ziehen Sie TOWER Bridge in den Ordner Programme.
- **Windows:** Starten Sie die EXE-Datei. Eine Installation ist nicht nötig; das Fenster nutzt WebView2, das Teil von Windows 11 ist.
- **Linux:** Machen Sie die AppImage-Datei ausführbar und starten Sie sie. Installieren Sie die udev-Regel aus dem Projekt, damit die App das Gerät ohne Administratorrechte öffnen kann.

### Hardware anschließen {#connect}

Stecken Sie das Climate Module und gegebenenfalls das Relay Module auf das Bridge Module und verbinden Sie es per USB. Die App findet die Module innerhalb weniger Sekunden. Wenn Sie Module bei laufender App wechseln, drücken Sie im Dashboard **Neu suchen**.

![So wird die Hardware angeschlossen](diagrams/hardware.svg)

Das Relay Module und die Tags sind optional, daher die gestrichelten Rahmen.

Das Bridge Module hat zwei I²C-Kanäle, und auf beiden können Sensoren sitzen, zum Beispiel das Climate Module drinnen an Kanal 0 und Tags draußen an Kanal 1. Die App sucht auf beiden Kanälen und findet einen Tag, der bei laufender App angeschlossen wird, innerhalb einer Minute.

### Menüleiste und Infobereich {#tray}

Das Symbol zeigt den aktuellen Wert der in den Einstellungen gewählten Messgröße. Sein Menü öffnet das Dashboard, listet alle Messwerte und den Verbindungsstatus auf, schaltet **Bei Anmeldung öffnen** und MQTT ein oder aus und beendet die App. Wenn Sie das Dashboard-Fenster schließen, läuft die App weiter. Messen mehrere Sensoren eine Messgröße, auf beiden Kanälen oder nebeneinander auf einem, etwa das Climate Module und ein Humidity Tag, hat jeder eine eigene Zeile, Kanal 0 zuerst: Die Zeile des ersten Sensors heißt nur *Temperatur*, die anderen nennen ihr Modul dazu, zum Beispiel *Temperatur (Humidity Tag)*. Ist eine neuere Version von TOWER Bridge erschienen, beginnt das Menü mit **Update verfügbar**, das ihre Download-Seite öffnet ([Updates](#updates)).

## Dashboard {#dashboard}

Das Dashboard zeigt das Relay Module, den letzten Wert jeder Messgröße mit Diagramm, die Karten von TOWER NFC Tag und TOWER GPS Module, wenn sie angeschlossen sind, und das TOWER Bridge Module. **Einklappen** unten in der Seitenleiste klappt sie auf ihre Symbole ein; der Pfeil an derselben Stelle klappt sie wieder aus. Ein Panel oder eine Linie hat nur, was gerade angeschlossen ist; die Messwerte eines inzwischen getrennten Moduls bleiben auf der Seite Daten. **Letzte Aktualisierung** oben gibt an, wann zuletzt gemessen wurde. Daneben legt **Intervall** fest, wie oft die Sensoren messen, von 5 Sekunden bis 3 Minuten (standardmäßig 20 Sekunden).

![Das Dashboard](images/de/dashboard.webp)

### Diagramme {#charts}

![Teile eines Diagramm-Panels](diagrams/chart-card.svg)

1. **Farbe:** wählt die Linienfarbe.
2. **Datenquelle:** Zeigen Sie auf das Symbol ⓘ, um Modul, I²C-Kanal, Adresse und Sensor der Werte zu sehen.
3. **Zurücksetzen:** kehrt zum gewählten Zeitraum zurück.
4. **Maximieren:** vergrößert das Diagramm; ein weiterer Klick oder <kbd>Esc</kbd> stellt es wieder her.
5. **Verschieben:** Ziehen Sie das Panel an eine neue Stelle; die Reihenfolge wird gespeichert.
6. **Diagramm:** Zeigen Sie darauf, um den genauen Wert und die Uhrzeit zu sehen.
7. **Min., Ø, Max.:** für den sichtbaren Bereich. Ein Klick blendet die zugehörige Linie im Diagramm ein oder aus.

Wählen Sie den Zeitraum über den Diagrammen, von 1 Stunde bis 365 Tage. Alle Diagramme einer Seite bewegen sich gemeinsam.

| Aktion | So geht es |
|---|---|
| Verschieben | Diagramm nach links oder rechts ziehen |
| Zoomen | <kbd>Strg</kbd> + Scrollen (<kbd>⌘</kbd> + Scrollen unter macOS) oder Zoomgeste auf dem Touchpad |
| Bereich vergrößern | <kbd>Umschalt</kbd> + Ziehen |
| Zurück zum Zeitraum | Zurücksetzen-Symbol (4) |

Ein roter Rand oben an einem Panel bedeutet, dass der Wert außerhalb seiner Alarmgrenzen liegt; im Diagramm ist der Bereich jenseits der Grenze hellrot hinterlegt.

Wird dieselbe Messgröße auf beiden Kanälen gemessen, etwa die Temperatur vom Climate Module und vom Humidity Tag, zeigt ihr Panel beide Werte, für jeden Kanal eine Linie in eigener Farbe und unter dem Diagramm je eine Zeile mit Min, Mittel und Max. Der farbige Punkt am Anfang einer Zeile wählt die Farbe ihrer Linie; die Spaltenköpfe blenden die Min-, Mittel- und Max-Linien ein oder aus. Ein Klick auf den Namen einer Zeile, etwa *Humidity Tag*, blendet ihre Linie im Diagramm aus; die Zeile wird grau, und ein weiterer Klick holt die Linie zurück. Eine Linie bleibt immer. Ebenso bei mehreren Sensoren einer Messgröße an einem Kanal, etwa einem Humidity Tag oder Temperature Tag neben dem Climate Module: Jeder hat seine eigene Linie in einer Farbe, die kein Kanal verwendet. Eine ausgeblendete Linie eines solchen Sensors kommt zurück, wenn das Fenster geschlossen wird.

![Ein Panel mit zwei Quellen](images/de/chart.webp)

### Relay Module {#relay}

![Das Panel des Relay Module](images/de/relay.webp)

Das Relais ist bistabil und behält seine Stellung auch ohne Strom. Sein Zustand ist **TRUE** (grüne LED am Modul) oder **FALSE** (rote LED). Nach einem Stromausfall kennt die App die Stellung nicht; der Zustand ist **Unbekannt**, bis Sie das Relais einmal schalten.

![Zustände des Relais](diagrams/relay-states.svg)

- **TRUE aktivieren** und **FALSE aktivieren** schalten das Relais.
- **Impuls TRUE** und **Impuls FALSE** schalten für die **Impulsdauer** (0,5 s bis 1 Stunde, standardmäßig 2 s) in diesen Zustand und danach zurück. Die Schaltfläche füllt sich, während der Impuls läuft. Ein weiterer Klick beendet den Impuls vorzeitig.

![Ein Impuls auf TRUE](diagrams/relay-pulse.svg)

### CO₂, eCO₂ und VOC {#air}

CO₂- und VOC-Panels erscheinen, wenn ein TOWER CO2 Module, ein VOC-LP Tag oder ein VOC Tag angeschlossen ist.

- **CO₂** in ppm. Der erste Wert kommt etwa eine Minute nach dem Start, während das Modul seinen Kondensator lädt; danach wird bei jeder Messung gemessen, höchstens alle 16 Sekunden. Der Wert ist rauschgefiltert und mit dem Barometer, falls vorhanden, auf den Luftdruck korrigiert. Der Sensor korrigiert seine Basislinie alle 8 Tage selbst, lüften Sie den Raum also ab und zu; nach einem Neustart pendeln sich die Werte innerhalb weniger Tage ein.
- **VOC** (flüchtige organische Verbindungen gesamt) in ppb. Ein VOC-LP Tag misst alle 30 Sekunden, die ersten Werte kommen nach etwa fünf Minuten Aufwärmzeit; ein VOC Tag misst jede Sekunde, der erste Wert kommt nach etwa 15 Sekunden. Mit einem Feuchtesensor auf demselben Kanal wird der Wert auf die Feuchte korrigiert.
- **eCO₂** in ppm, nur von einem VOC Tag: eine Schätzung des CO₂ aus den VOC, keine Messung des CO₂.

Beide Sensoren behalten, was sie gelernt haben, auch wenn die App neu startet.

### GPS {#gps}

![Die GPS-Karte](images/de/gps.webp)

Die GPS-Karte erscheint, wenn ein TOWER GPS Module angeschlossen ist. Sie zeigt, ob der Empfänger eine Position bestimmt hat und wie viele Satelliten er nutzt; mit Position auch die Koordinaten, ihre Genauigkeit, die Höhe über dem Meer und die Zeit der Satelliten. Die Karte daneben funktioniert ohne Internet: Länder, Flüsse, Seen und Städte, die Position als roter Punkt. Ziehen verschiebt sie, gezoomt wird mit den Schaltflächen + und −, mit Strg/⌘ und dem Mausrad oder mit zwei Fingern; nach dem Verschieben holt eine dritte Schaltfläche die Position zurück in die Mitte. Für Straßen öffnet **Auf der Karte zeigen** die Position in OpenStreetMap. Die erste Positionsbestimmung kann einige Minuten dauern und braucht freie Sicht zum Himmel; mit einer Position leuchtet die grüne LED am Modul.

### TOWER NFC Tag {#nfc}

Der TOWER NFC Tag enthält eine Webadresse. Ein Telefon, das ihn berührt, öffnet sie, zum Beispiel eine Seite über den Raum oder das Gerät. Die Karte erscheint, wenn der Tag angeschlossen ist, und zeigt die Adresse auf dem Tag. Geben Sie eine neue ein und drücken Sie **Schreiben**; ohne `https://` wird es ergänzt. Adressen bis 240 Zeichen passen. Ein Tag ohne NDEF-Format wird beim ersten Schreiben formatiert; die Karte weist darauf hin. Für das [Dashboard auf dem Telefon](#phone) drücken Sie **Dashboard-Link schreiben**: Der Tag erhält den Link mit dem Nur-Lese-Token, und Telefone im selben Netzwerk öffnen damit das Dashboard. In das Feld vor der Schaltfläche gehört die Adresse, unter der Telefone diesen Computer erreichen; bleibt es leer, wird die darunter genannte Adresse verwendet. Unter **Das Dashboard auf dem Telefon zeigt** wählen Sie **Alle Werte**, oder **Nur ausgewählte** und haken die gemessenen Werte an, die das Dashboard zeigen soll. **Token verwenden** setzt den Nur-Lese-Token in den Link; für einen Link ohne ihn schalten Sie **Dashboard ohne Token** unter Einstellungen, API und MCP ein. Die Schaltfläche funktioniert, sobald **API-Server aktivieren** und **Netzwerkzugriff erlauben** eingeschaltet sind. Folgt die App einer entfernten Bridge, führt der Link zum Dashboard jenes Computers, mit seiner Adresse und seinem Nur-Lese-Token; die entfernte Bridge braucht dafür **Änderungen erlauben**.

### TOWER Bridge Module {#bridge}

Zeigt die auf jedem I²C-Kanal erkannten Module (auch das Relay Module). Ein TOWER LCD Module oder TOWER Sensor Module steht mit dem Hinweis **nicht unterstützt** in der Liste: Die App erkennt es, verwendet es aber nicht. **Identifizieren** lässt die LED am Bridge Module blinken. **Neu suchen** sucht erneut nach Modulen. Sind mehrere Bridge Module angeschlossen, warnt die Karte: Die App liest nur eines davon, das, dessen LED bei **Identifizieren** blinkt. Trennen Sie die anderen, sonst können sich Messwerte verschiedener Aufbauten vermischen. Die Karte steht auf dem Dashboard immer zuletzt.

## Daten {#data}

Zeigt die gespeicherten Messwerte für dieselben Zeitspannen wie das Dashboard, 1 Stunde bis 365 Tage, oder für einen eigenen Zeitraum als Tabelle, die neuesten oben. Jede Zeile mittelt einen Abschnitt, der mit dem Zeitraum wächst; wie lang er ist, steht unter der Tabelle. **CSV exportieren** und **XLSX exportieren** speichern jeden einzelnen Messwert des gewählten Zeitraums; XLSX-Dateien verwenden Ihr Datums- und Zeitformat. XLSX-Dateien nennen jede Zeit zweimal, als Ortszeit und in UTC (Spalte **Zeit (UTC)**), sodass sich die Stunde, die sich am Ende der Sommerzeit wiederholt, unterscheiden lässt; in CSV enthält `timestamp` den UTC-Versatz. Exporte enthalten eine Zeile pro Messung und I²C-Kanal und eine pro Messung jedes weiteren Sensors an einem Kanal (ein Humidity Tag neben dem Climate Module), den die letzte Spalte nennt. Die Diagramme sind im Dashboard. Folgt die App einer [entfernten Bridge](#remote-bridge), kommen die Tabelle, die Diagramme, die letzten Alarme und beide Exporte vom anderen Computer; CSV-Dateien werden so gespeichert, wie er sie schreibt, mit der Temperatur in der dort eingestellten Einheit.

![Daten](images/de/data.webp)

## Alarme {#alerts}

Legen Sie für jede Messgröße eine untere Grenze (**Unter**) und eine obere Grenze (**Über**) fest. Verlässt ein Wert seinen Bereich, erhalten Sie eine Benachrichtigung. Die Grenzen gelten auf beiden Kanälen; wird eine Messgröße auf beiden gemessen, nennt die Benachrichtigung das Modul.

![Alarmgrenzen](images/de/alerts.webp)

- **Hysterese:** wie weit der Wert in den zulässigen Bereich zurückkehren muss, bevor der Alarm endet, damit ein Wert nahe der Grenze nicht immer wieder Alarme auslöst.
- **Wiederholen nach:** die kürzeste Zeit zwischen zwei Benachrichtigungen für dieselbe Grenze. Verlässt ein Wert seinen Bereich früher wieder, kommt die Benachrichtigung nach Ablauf dieser Zeit, sofern er dann noch außerhalb liegt.
- **Benachrichtigen, wenn wieder normal:** meldet auch, wenn der Wert wieder im Bereich liegt.
- **Gerät getrennt:** meldet, wenn eine Minute lang keine Messung eintrifft.

![So wirkt die Hysterese](diagrams/hysteresis.svg)

Im Diagramm steigt der Wert über die Grenze: Der Alarm beginnt und Sie erhalten eine Benachrichtigung (rote Glocke). Ein Absinken in das Hystereseband beendet ihn nicht. Erst wenn der Wert unter das Band fällt, endet der Alarm; ist **Benachrichtigen, wenn wieder normal** eingeschaltet, kommt eine Benachrichtigung (grüne Glocke).

**Senden** bei Testbenachrichtigung prüft, ob Benachrichtigungen ankommen. Unter macOS bittet TOWER Bridge beim ersten Start um die Erlaubnis für Benachrichtigungen; sind sie ausgeschaltet, sagt **Senden** das, und **Einstellungen öffnen** öffnet die Stelle, an der Sie sie einschalten. Die letzten Alarme stehen unten.

## Einstellungen {#settings}

- **Allgemein:** Erscheinungsbild (System, hell, dunkel), Sprache, Datumsformat, Zeitformat, Dezimaltrennzeichen (Punkt oder Komma; „Automatisch“ richtet sich nach der Sprache), Temperatureinheit, der Wert neben dem Symbol in der Menüleiste oder im Infobereich und das Öffnen bei Anmeldung.
- **Bridge:** Bridges an anderen Computern, denen die App folgen kann, jede mit eigenem Namen ([Entfernte Bridge](#remote-bridge)). Das Bridge Module an diesem Computer braucht keine Einstellung.
- **Messung:** der Luftdruck auf Meereshöhe für die Höhenschätzung und die I²C-Kanäle, auf denen nach Sensoren gesucht wird („Automatisch“ nutzt beide).
- **Daten:** wie lange Messwerte aufbewahrt werden und wo der Datenordner liegt.
- **Info:** die Version und ob eine neuere erschienen ist ([Updates](#updates)).

### Entfernte Bridge {#remote-bridge}

Das Bridge Module kann auch an einem anderen Computer stecken, etwa einem Raspberry Pi, auf dem `tower-bridge-cli run` läuft ([Kommandozeile](#cli)). Beenden Sie dort `run` und schalten Sie seinen API-Server mit Netzwerkzugriff und Änderungen ein: `tower-bridge-cli config set api.enabled true` und dasselbe mit `api.allow_lan` und `api.allow_control`. Mit Änderungen kann diese App das Relais schalten, den NFC Tag beschreiben und Alarmgrenzen ändern. `tower-bridge-cli config get api.token` gibt das Zugriffstoken aus. Starten Sie danach `run` wieder.

Öffnen Sie in dieser App die Einstellungen, klicken Sie unter Bridge auf **Bridge hinzufügen** und füllen Sie die Felder **Name** (zum Beispiel Büro), **Adresse** (zum Beispiel `raspberrypi.local`, mit `:Port`, wenn nicht 8180) und **Zugriffstoken** aus. Das Hinzufügen wechselt nicht zu der Bridge: Wählen Sie sie im Menü oben in der Seitenleiste, wo **Dieser Computer** das hier angeschlossene Bridge Module ist. **Im Netzwerk gefunden** unter Bridge listet die Computer, deren API-Server sich im Netzwerk ankündigt (siehe [API und MCP](#api)); die Auswahl fügt ihn als neue Bridge mit IP-Adresse und Port hinzu, geben Sie dann sein Zugriffstoken ein. Die IP-Adresse kann sich ändern, wenn der Router eine neue vergibt; ein Name wie raspberrypi.local bleibt gültig. Dashboard, Relais, GPS, NFC und Alarme funktionieren dann wie mit einer Bridge an diesem Computer, und nach einem Verbindungsabbruch verbindet sich die App von selbst wieder. Den Verlauf speichert, die Alarmgrenzen überwacht und per MQTT veröffentlicht der andere Computer: Hier geänderte Alarmgrenzen werden dort gespeichert, das Messintervall wird dort eingestellt, und Messung, MQTT sowie API und MCP sind hier ausgeblendet.

Fügen Sie für jeden Computer eine Bridge hinzu, etwa Büro und Lager. Die App folgt nur der gewählten Bridge; ihr Name steht am Anfang der Benachrichtigungen, im Menü der Menüleiste oder des Infobereichs und unter dem Titel der Seite Alarme. Ein Name darf weder leer noch gleich dem einer anderen Bridge sein. **Entfernen** löscht eine Bridge sofort und ohne Rückfrage aus der Liste; war sie gewählt, kehrt die App zu diesem Computer zurück. Die Wahl bleibt nach einem Neustart der App erhalten.

Für eine verschlüsselte Verbindung führen Sie dort vor dem Start von `run` noch `tower-bridge-cli config set api.tls true` aus; ihr Protokoll und `tower-bridge-cli status` zeigen dann den SHA-256-Fingerabdruck des Zertifikats. Schalten Sie hier **Verschlüsselte Verbindung (HTTPS)** ein und fügen Sie diesen Fingerabdruck unter **Fingerabdruck des Zertifikats** ein. Die App verbindet sich nur mit einer entfernten Bridge, deren Zertifikat dazu passt, und sendet keiner anderen etwas, auch nicht das Token. Ändert sich das Zertifikat später (dort gelöscht und neu erstellt), meldet das Dashboard, dass es nicht übereinstimmt, bis Sie den neuen Fingerabdruck einfügen; hat es niemand ersetzt, könnte jemand mithören.

Ohne HTTPS werden Token und Daten unverschlüsselt übertragen; verwenden Sie eine entfernte Bridge dann nur in einem Netzwerk, dem Sie vertrauen. Auch ein VPN wie Tailscale oder WireGuard verschlüsselt die Verbindung und erreicht die entfernte Bridge auch außerhalb des lokalen Netzwerks; die Adresse ist dann ihre Adresse im VPN. Solange die App einer entfernten Bridge folgt, läuft in ihr kein API-Server, sodass `tower-bridge-cli`-Befehle auf diesem Computer mit dem Exit-Code 3 enden.

### MQTT {#mqtt}

![So verbindet sich andere Software](diagrams/integrations.svg)

MQTT ist standardmäßig aus. Eingeschaltet veröffentlicht die App jeden Messwert auf Ihrem eigenen MQTT-Broker, zum Beispiel Mosquitto oder dem Broker in Home Assistant; einen eigenen Broker betreibt sie nicht. Geben Sie die **Broker-Adresse** ein und bei Bedarf Port, TLS und Anmeldung. Änderungen gelten sofort, und die App verbindet sich von selbst neu, wenn der Broker weg war. Der Status unter dem Schalter zeigt, ob sie verbunden ist.

Jeder Messwert wird als Retained-Nachricht unter dem Topic-Präfix (standardmäßig `tower`) mit dem I²C-Kanal am Ende veröffentlicht: `tower/temperature/0`, `tower/humidity/0`, `tower/illuminance/0`, `tower/pressure/0` und `tower/altitude/0`. Sensoren an Kanal 1 veröffentlichen auf `tower/temperature/1` und so weiter. Ein TOWER CO2 Module veröffentlicht auf `tower/co2/0` (ppm), ein VOC-LP Tag oder ein VOC Tag auf `tower/voc/0` (ppb), ein VOC Tag auch auf `tower/eco2/0` (ppm) und ein TOWER GPS Module auf `tower/gps/0/latitude`, `/longitude`, `/altitude` und `/satellites`. Der Relaiszustand wird auf `tower/relay/0` (dem Kanal des Relay Module) als `true`, `false` oder, solange er unbekannt ist, `null` veröffentlicht. `tower/status` meldet `online`, solange die App veröffentlicht, und `offline`, wenn sie aufhört. Ein weiterer Sensor einer Messgröße an einem Kanal, etwa ein Humidity Tag neben dem Climate Module, veröffentlicht eine Ebene tiefer, ab 1 nummeriert: `tower/humidity/0/1`. `tower/humidity/0` behält den Wert des Climate Module. Die Nummern folgen der Reihenfolge der Chips und ihrer Adressen; sie verschieben sich, wenn ein Sensor hinzukommt oder wegfällt, der in dieser Reihenfolge früher steht.

Mit eingeschaltetem **Relaissteuerung erlauben** nimmt das Relais `true` oder `false` auf `tower/relay/0/set` und einen Impuls auf `tower/relay/0/pulse` an.

### API und MCP {#api}

Der optionale lokale Server bietet eine REST-API, Prometheus-Metriken und einen MCP-Server für KI-Assistenten; standardmäßig ist er aus. Änderungen wie Alarmgrenzen, das Schalten des Relais oder das Beschreiben des NFC Tags erfordern **Änderungen erlauben**. Andere Computer müssen das in den Einstellungen angezeigte Zugriffstoken senden. Das **Nur-Lese-Token** darf nur die aktuellen Werte, den Verlauf und die Alarme lesen; **Neu** ersetzt es und beendet den Zugriff des alten. Mit eingeschaltetem **HTTPS** müssen sie sich außerdem über HTTPS verbinden; die Einstellungen zeigen den Fingerabdruck des Zertifikats (SHA-256), den Sie auf dem Computer, der sich hierher verbindet, unter Einstellungen, Bridge einfügen. Das Zertifikat liegt im Datenordner als `api-cert.pem` und `api-key.pem`; für ein neues löschen Sie beide und schalten den API-Server aus und wieder ein. Mit **Im Netzwerk ankündigen** (standardmäßig an) und **Netzwerkzugriff erlauben** finden andere Computer im Netzwerk diesen Server in ihren Bridge-Einstellungen unter Im Netzwerk gefunden.

### Dashboard auf dem Telefon {#phone}

Ein Telefon im selben Netzwerk kann die aktuellen Werte und Diagramme im Webbrowser zeigen, ohne App. Schalten Sie in den Einstellungen **API-Server aktivieren** und **Netzwerkzugriff erlauben** ein und öffnen Sie auf dem Telefon `http://<Adresse dieses Computers>:8180/#t=<Token>`, mit dem **Nur-Lese-Token** aus den Einstellungen nach `#t=`. Mit `?metrics=temperature,humidity` nach `/` zeigt die Seite nur diese Werte. Die Seite liest nur: Sie zeigt die Werte, die Diagramme über den gewählten Zeitraum und die aktiven Alarme, in der Sprache und im hellen oder dunklen Modus des Telefons. Sie kann auf höchstens 6 Seiten gleichzeitig geöffnet sein, auf einem Telefon auf höchstens 2. Wer den Tag berührt oder den Link sieht, kann im selben Netzwerk die Werte lesen. Ein Link mit gewählten Werten legt nur fest, was die Seite zeigt: Sein Token kann auch die anderen lesen. **Neu** beim Nur-Lese-Token beendet alle Links mit dem alten Token; schreiben Sie den Dashboard-Link danach erneut auf den Tag. Mit **Dashboard ohne Token** kann jeder in diesem Netzwerk die Seite ohne Token öffnen, und die NFC-Karte kann einen Link ohne Token schreiben. Ohne Token öffnet sich das Dashboard nur über eine IP-Adresse, einen `.local`-Namen oder einen Computernamen ohne Domain. Eine solche Seite liest nur, wie der Nur-Lese-Token; der Rest der API, `/metrics` und MCP brauchen weiter einen Token. Es gibt nichts zu erneuern und nichts zu widerrufen: Schalten Sie die Einstellung aus, um die Seite für Telefone ohne Token zu schließen. Mit eingeschaltetem **HTTPS** beginnt der Link mit `https://`, und der Browser des Telefons warnt, dass die Verbindung nicht privat ist, weil dieser Computer sein Zertifikat selbst erstellt hat. Öffnen Sie die Details des Zertifikats und vergleichen Sie Anfang und Ende seines SHA-256-Fingerabdrucks, etwa die ersten und letzten vier Zeichenpaare, mit dem Fingerabdruck in den Einstellungen unter API und MCP. Fahren Sie nur fort, wenn sie übereinstimmen. Ohne HTTPS ist die Verbindung unverschlüsseltes HTTP, verwenden Sie sie daher nur in einem Netzwerk, dem Sie vertrauen. Die Seite entfernt das Token nach dem Öffnen aus der Adresse, daher funktioniert ein Lesezeichen oder Startbildschirm-Symbol der geöffneten Seite nicht: Öffnen Sie wieder den ursprünglichen Link. Der NFC Tag kann diesen Link tragen, siehe [TOWER NFC Tag](#nfc). Telefone öffnen die auf dem Tag gespeicherte Adresse, geben Sie diesem Computer daher eine feste Adresse oder reservieren Sie seine Adresse in den DHCP-Einstellungen des Routers. Namen auf `.local` funktionieren unter Android nicht zuverlässig.

### Updates {#updates}

Einmal täglich fragt TOWER Bridge bei GitHub nach der neuesten Version; sonst wird nichts gesendet. Ist eine neuere Version erschienen, beginnt das Menü in der Menüleiste oder im Infobereich mit **Update verfügbar**, das Dashboard zeigt einen Hinweis, und eine Benachrichtigung meldet es einmal pro Version. **Herunterladen** öffnet die Seite der Version mit ihren Dateien und Änderungen. Die App aktualisiert sich nicht selbst.

Um die neue Version zu installieren, beenden Sie TOWER Bridge über sein Menü und dann:

- **macOS:** Öffnen Sie die neue DMG-Datei und ziehen Sie TOWER Bridge in den Ordner Programme, wo es die alte Version ersetzt.
- **Windows:** Löschen Sie die alte EXE-Datei und starten Sie die neue. Im portablen Modus legen Sie die neue EXE neben den Ordner `data`.
- **Linux:** Löschen Sie die alte AppImage-Datei, machen Sie die neue ausführbar und starten Sie sie.

Wenn Sie die alte Datei vor dem ersten Start der neuen löschen, geht **Bei Anmeldung öffnen** auf die neue über. Einstellungen und Verlauf bleiben erhalten.

Info am Ende der Einstellungen zeigt die Version, das Ergebnis der letzten Prüfung und **Jetzt suchen**. Schalten Sie **Nach Updates suchen** aus, um die tägliche Prüfung zu beenden; **Jetzt suchen** funktioniert weiterhin.

## Kommandozeile {#cli}

`tower-bridge-cli` ist die fensterlose Variante dieser App, für ein Terminal oder einen Rechner ohne grafische Oberfläche, etwa einen Raspberry Pi neben der Bridge. Sie teilt die Einstellungen und den Verlauf mit dieser App:

- `tower-bridge-cli` allein öffnet ein Dashboard im Terminal: die Werte mit Diagrammen, das Relais, GPS, NFC, Alarme und das Protokoll;
- `status`, `watch`, `relay`, `gps`, `nfc` und `export` geben aus, was die App zeigt, als Text oder als JSON für Skripte;
- `tower-bridge-cli run` tut, was diese App tut, nur ohne Fenster: Es speichert den Verlauf, überwacht die Alarmgrenzen, veröffentlicht per MQTT und bietet die [API](#api).

Es läuft immer nur eines davon, denn nur ein Programm kann die Bridge benutzen. Solange diese App läuft, gehen die Befehle über ihren API-Server; schalten Sie ihn deshalb unter [API und MCP](#api) ein. Um das Relais über die Kommandozeile zu schalten, muss **Änderungen erlauben** eingeschaltet sein. Die vollständige Beschreibung steht in docs/cli.md im Quellcode.

## Fehlerbehebung {#troubleshooting}

- **Gerät nicht verbunden:** Prüfen Sie das USB-Kabel. Nur ein Programm kann das Gerät gleichzeitig nutzen; beenden Sie daher andere Werkzeuge, die es belegen könnten.
- **Es läuft bereits eine andere Instanz von TOWER Bridge:** `tower-bridge-cli run` oder sein Dashboard hält die Bridge und die Daten dieser App. Beenden Sie es und starten Sie die App erneut.
- **Entfernte Bridge nicht erreichbar:** Prüfen Sie die **Adresse**, ob der andere Computer eingeschaltet ist und ob dort `tower-bridge-cli run` mit `api.enabled` und `api.allow_lan` läuft ([Entfernte Bridge](#remote-bridge)).
- **Entfernte Bridge hat das Token abgelehnt:** Geben Sie es auf dem anderen Computer mit `tower-bridge-cli config get api.token` erneut aus und fügen Sie es unter **Zugriffstoken** ein.
- **Die entfernte Bridge erlaubt keine Änderungen:** Beenden Sie dort `run`, führen Sie `tower-bridge-cli config set api.allow_control true` aus und starten Sie `run` wieder.
- **Keine Berechtigung (Linux):** Installieren Sie die [udev-Regel](#install) und schließen Sie das Gerät neu an.
- **Keine Sensoren gefunden:** Prüfen Sie, ob Module und Tags richtig sitzen, und drücken Sie **Neu suchen**. Lassen Sie die I²C-Kanäle auf „Automatisch“ oder stellen Sie den Kanal ein, an dem sie angeschlossen sind.
- **Zwei Geräte an einer I²C-Adresse:** Ein Lux Meter Tag oder Barometer Tag am selben Kanal wie ein Climate Module nutzt die Adresse des Sensors im Modul, und beide liefern falsche Werte. Schließen Sie den Tag am anderen Kanal an. Ein Humidity Tag und ein Temperature Tag können neben einem Climate Module R2 bleiben. Innerhalb einer Minute nach dem Anschließen (bei einem später hinzugefügten Tag innerhalb von 10 Minuten) warnt die App mit dem Hinweis **Zwei Geräte an einer I²C-Adresse**, der den Sensor und den Kanal für den Tag nennt.
- **Relaiszustand unbekannt:** Schalten Sie das Relais einmal mit TRUE aktivieren oder FALSE aktivieren.
- **Keine Benachrichtigungen:** Erlauben Sie Benachrichtigungen für TOWER Bridge in den Systemeinstellungen und verwenden Sie **Senden** bei Testbenachrichtigung.

## Über {#about}

TOWER Bridge ist Open Source unter der MIT-Lizenz, © HARDWARIO a.s. Die Dokumentation der TOWER-Plattform finden Sie unter [docs.hardwario.com/tower](https://docs.hardwario.com/tower/); die Hardware gibt es im [HARDWARIO Onlineshop](https://www.hardwario.store/).

TOWER Bridge enthält Software, Schriften, Symbole und Kartendaten anderer Urheber; ihre Lizenzen stehen unter [Lizenzen von Drittanbietern](#notices).
