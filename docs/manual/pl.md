# Instrukcja aplikacji TOWER Bridge

TOWER Bridge pokazuje odczyty z modułu HARDWARIO TOWER Climate Module i tagów czujników TOWER podłączonych przez TOWER Bridge Module, przechowuje ich historię i przełącza TOWER Relay Module. Instrukcja opisuje wersję {version}.

## Wprowadzenie {#introduction}

Potrzebujesz:

- **TOWER Bridge Module** podłączonego do komputera przez USB.
- **TOWER Climate Module** (rewizja R1 lub R2) do pomiaru temperatury, wilgotności względnej, natężenia oświetlenia i ciśnienia atmosferycznego.
- Opcjonalnie tagi czujników TOWER, same lub obok Climate Module:
  - **TOWER Humidity Tag**
  - **TOWER Temperature Tag**
  - **TOWER Lux Meter Tag**
  - **TOWER Barometer Tag**
- Opcjonalnie **TOWER Relay Module**, przekaźnika bistabilnego, którym sterujesz z aplikacji.
- Opcjonalnie **TOWER NFC Tag**, który przekazuje wybrany przez Ciebie adres internetowy telefonowi, który go dotknie.
- Opcjonalnie **TOWER CO2 Module** (dwutlenek węgla), **TOWER VOC-LP Tag** (lotne związki organiczne) i **TOWER GPS Module** (pozycja).
- Opcjonalnie **TOWER Sensor Module**, którego przełączanym napięciem zasilania i rezystorami pull-up sterujesz z aplikacji i którego wejście C aplikacja potrafi odczytywać ([Sensor Module](#sensor-module)).

Aplikacja działa na pasku menu (macOS) lub w zasobniku systemowym (Windows, Linux). Mierzy także przy zamkniętym oknie.

## Pierwsze kroki {#getting-started}

### Instalacja {#install}

- **macOS:** otwórz plik DMG i przeciągnij TOWER Bridge do folderu Aplikacje.
- **Windows:** uruchom plik EXE. Instalacja nie jest potrzebna; okno korzysta z WebView2, który jest częścią Windows 11.
- **Linux:** nadaj plikowi AppImage prawo do uruchamiania i uruchom go. Zainstaluj regułę udev z projektu, aby aplikacja mogła otworzyć urządzenie bez uprawnień administratora.

### Podłączenie sprzętu {#connect}

Włóż Climate Module, a jeśli go masz, także Relay Module, do Bridge Module i podłącz go przez USB. Aplikacja znajdzie moduły w ciągu kilku sekund. Po wymianie modułów w trakcie działania aplikacji naciśnij na Pulpicie **Wyszukaj ponownie**.

![Jak podłączyć sprzęt](diagrams/hardware.svg)

Relay Module i tagi są opcjonalne, dlatego mają przerywany obrys.

Bridge Module ma dwa kanały I²C, a czujniki mogą być na obu, na przykład Climate Module w środku na kanale 0 i tagi na zewnątrz na kanale 1. Aplikacja szuka na obu kanałach, a tag podłączony w trakcie działania znajduje w ciągu minuty.

### Pasek menu i zasobnik {#tray}

Ikona pokazuje bieżącą wartość wielkości wybranej w ustawieniach. Jej menu otwiera pulpit, wyświetla wszystkie odczyty i stan połączenia, włącza i wyłącza **Uruchamiaj przy logowaniu** oraz MQTT i zamyka aplikację. Po zamknięciu okna pulpitu aplikacja działa dalej. Gdy wielkość jest mierzona na obu kanałach, menu pokazuje obie wartości, najpierw kanał 0. Gdy ukaże się nowsza wersja TOWER Bridge, menu zaczyna się od pozycji **Dostępna aktualizacja**, która otwiera jej stronę pobierania ([Aktualizacje](#updates)).

## Pulpit {#dashboard}

Pulpit pokazuje Relay Module, ostatnią wartość każdej wielkości z wykresem, karty TOWER NFC Tag, TOWER GPS Module i TOWER Sensor Module (Wejścia i wyjścia), gdy są podłączone, oraz TOWER Bridge Module. **Zwiń** na dole panelu bocznego zwija go do ikon; strzałka w tym samym miejscu rozwija go z powrotem. Panel lub linię ma tylko to, co jest teraz podłączone; odczyty modułu odłączonego w międzyczasie pozostają na stronie Dane. **Ostatnia aktualizacja** u góry mówi, kiedy wykonano ostatni pomiar. Obok **Interwał** określa, jak często czujniki wykonują pomiar, od 5 sekund do 3 minut (domyślnie 20 sekund).

![Pulpit](images/pl/dashboard.webp)

### Wykresy {#charts}

![Części panelu z wykresem](diagrams/chart-card.svg)

1. **Kolor:** wybiera kolor linii.
2. **Źródło danych:** wskaż ikonę ⓘ, aby zobaczyć moduł, kanał I²C, adres i czujnik, z którego pochodzą wartości.
3. **Reset:** przywraca wybrany zakres czasu.
4. **Maksymalizacja:** powiększa wykres; ponowne kliknięcie lub klawisz <kbd>Esc</kbd> go przywraca.
5. **Przesuwanie panelu:** przeciągnij panel w nowe miejsce; kolejność zostanie zapamiętana.
6. **Wykres:** wskaż go, aby zobaczyć dokładną wartość i czas.
7. **min, śr., maks.:** dla widocznego zakresu. Kliknięcie pokazuje lub ukrywa ich linię na wykresie.

Zakres czasu wybierz nad wykresami, od 1 godziny do 365 dni. Wszystkie wykresy na stronie przesuwają się razem.

| Czynność | Jak to zrobić |
|---|---|
| Przesuwanie | Przeciągnij wykres w lewo lub w prawo |
| Powiększanie | <kbd>Ctrl</kbd> + przewijanie (w macOS <kbd>⌘</kbd> + przewijanie) lub gest na touchpadzie |
| Powiększenie zakresu | <kbd>Shift</kbd> + przeciągnięcie |
| Powrót do zakresu czasu | Ikona resetu (4) |

Czerwona krawędź u góry panelu oznacza, że wartość jest poza limitami alarmu; na wykresie obszar poza limitem ma jasnoczerwone tło.

Gdy ta sama wielkość jest mierzona na obu kanałach, na przykład temperaturę mierzą Climate Module i Humidity Tag, jej panel pokazuje obie wartości, dla każdego kanału linię we własnym kolorze, a pod wykresem dla każdego z nich wiersz z min, średnią i max. Kolorowa kropka na początku wiersza wybiera kolor jego linii, a nagłówki kolumn włączają i wyłączają linie min, średniej i max. Kliknięcie nazwy wiersza, na przykład *Humidity Tag*, ukrywa jego linię na wykresie; wiersz robi się szary, a kolejne kliknięcie przywraca linię. Jedna linia zawsze zostaje. Tak samo, gdy jedną wielkość mierzy kilka czujników na jednym kanale, na przykład Humidity Tag lub Temperature Tag obok Climate Module: każdy ma własną linię nazwaną od swojego modułu.

![Panel z dwoma źródłami](images/pl/chart.webp)

### Relay Module {#relay}

![Panel Relay Module](images/pl/relay.webp)

Przekaźnik jest bistabilny, więc utrzymuje położenie bez zasilania. Jego stan to **TRUE** (zielona dioda na module) lub **FALSE** (czerwona dioda). Po zaniku zasilania aplikacja nie zna położenia; stan jest **Nieznany**, dopóki raz nie przełączysz przekaźnika.

![Stany przekaźnika](diagrams/relay-states.svg)

- **Aktywuj TRUE** i **Aktywuj FALSE** przełączają przekaźnik.
- **Impuls TRUE** i **Impuls FALSE** przełączają do danego stanu na czas ustawiony w polu **Czas impulsu** (od 0,5 s do 1 godziny, domyślnie 2 s), a potem z powrotem. Przycisk wypełnia się w trakcie impulsu. Ponowne kliknięcie kończy impuls wcześniej.

![Impuls do stanu TRUE](diagrams/relay-pulse.svg)

### Sensor Module {#sensor-module}

![Karta Wejścia i wyjścia](images/pl/io.webp)

Karta **Wejścia i wyjścia** pojawia się, gdy podłączony jest TOWER Sensor Module. Aplikacja sama rozpoznaje jego rewizję (R1.0 lub R1.1) i używa pierwszego Sensor Module, jaki znajdzie. Przez Bridge Module sięga do trzech rzeczy:

- **VDD** włącza i wyłącza napięcie zasilania na zacisku 3, na przykład dla czujnika podłączonego do modułu. Ten przełącznik ma tylko rewizja R1.1.
- **A** i **B** wybierają dla swojego zacisku rezystor pull-up: **Wyłączone**, 4,7 kΩ lub 56 Ω. Na jednym zacisku nigdy nie są włączone oba rezystory naraz, więc wybór jednego wyłącza drugi.
- **C** pokazuje poziom na zacisku C, **Wysoki** lub **Niski**, gdy włączone jest **Odczytuj wejście C** (zobacz Wejście C poniżej).

Pokazywany jest tylko bieżący stan: nie jest zapisywany w historii i nie ma wykresu. Stan podają także [MQTT](#mqtt), [API](#api) i [wiersz poleceń](#cli); przez nie można również ustawiać wyjścia. Wyjścia są statyczne, to nie impulsy jak w przekaźniku, dlatego po zamknięciu aplikacji zostają w ustawionym stanie.

**Co nie działa.** Zacisków A i B nie da się odczytać przez Bridge Module, ani jako wejść cyfrowych, ani analogowych, a 1-Wire nie jest dostępne: A i B są wyprowadzone na piny P4 i P5 złącza modułu, a Bridge Module tych dwóch pinów nie łączy. Przetworniki wejść analogowych i 1-Wire są w Core Module, więc odczyt zacisków A i B, wartości analogowe i 1-Wire wymagają Core Module zamiast Bridge Module. Karta mówi o tym w uwadze, która jest widoczna zawsze.

**Zaciski.** W rewizji R1.1 zaciski mają takie znaczenie:

| Zacisk | Sygnał | Uwagi |
|---|---|---|
| 1 | A | Aplikacja przełącza jego pull-up. |
| 2 | GND | Masa. |
| 3 | VDD | Napięcie zasilania, włączone tylko wtedy, gdy włączone jest **VDD**. |
| 4 | GND lub C | Przy dostawie masa; wejście C po zmianie opisanej poniżej. |
| 5 | B | Tak samo jak A. |

Rewizja R1.0 ma zaciski A, GND, GND i B: nie ma przełączanego VDD ani zacisku C.

**Wejście C.** Zacisk 4 jest przy dostawie masą, bo łączy go z masą rezystor R20 (0 Ω). Aby używać go jako zacisku C, usuń R20 i zamiast niego zamontuj jako R21 rezystor 0 Ω. Wtedy:

- Zacisk C potrzebuje pull-upu (albo źródła, które wymusza na linii poziom wysoki i niski). Pin Bridge Module nie ma własnego pull-upu ani pull-downu, więc niepodłączona linia pokazuje przypadkowe poziomy. Dlatego **Odczytuj wejście C** jest domyślnie wyłączone; włączaj je tylko wtedy, gdy zacisk C jest podłączony.
- Aplikacja musi sięgać do Bridge Module bezpośrednio przez USB HID. W Linuksie sterownik jądra hid_ft260 nie może przejąć Bridge Module; jak to zrobić, opisuje plik docs/linux.md w kodzie źródłowym; jeśli sterownik mimo to przejmie Bridge Module, karta o tym informuje (zobacz [Rozwiązywanie problemów](#troubleshooting)). Wyjścia działają tak czy inaczej.
- Aplikacja sprawdza wejście co 25 ms, więc zmiana pojawia się 25 do 50 ms po zboczu, a impuls krótszy niż około 50 ms może zostać pominięty. Podczas przełączania cewki przekaźnika (około jednej trzeciej sekundy), wyszukiwania modułów (raz na minutę, albo co 2 sekundy, dopóki nie jest podłączony żaden czujnik, i po **Wyszukaj ponownie**), zapisu NFC Tagu i krótkich fragmentów każdego pomiaru wejście nie jest sprawdzane; impuls, który w całości wypada w takiej przerwie, także zostaje pominięty.

**Ostrzeżenie.** Pull-up 56 Ω na zacisku zwartym do masy lub trzymanym w stanie niskim przez styk albo wyjście pobiera przez przełącznik modułu z zasilania Bridge Module około 59 mA, dopóki to trwa. Używaj 56 Ω tylko tam, gdzie potrzebny jest mocny pull-up, a linia nie jest długo trzymana nisko; w przeciwnym razie wybierz 4,7 kΩ.

### CO₂ i VOC {#air}

Panele CO₂ i VOC pojawiają się, gdy podłączony jest TOWER CO2 Module lub VOC-LP Tag.

- **CO₂** w ppm. Pierwsza wartość pojawia się około minuty po uruchomieniu, gdy moduł ładuje kondensator; potem jest mierzona przy każdym pomiarze, najwyżej co 16 sekund. Wartość jest odfiltrowana z szumu i skorygowana o ciśnienie powietrza z barometru, jeśli jest podłączony. Czujnik co 8 dni sam koryguje swoją linię bazową, dlatego czasem przewietrz pomieszczenie; po nowym uruchomieniu wartości stabilizują się w ciągu kilku dni.
- **VOC** (lotne związki organiczne łącznie) w ppb, mierzone co 30 sekund. Pierwsze wartości pojawiają się po około pięciu minutach rozgrzewania. Z czujnikiem wilgotności na tym samym kanale wartość jest korygowana o wilgotność.

Oba czujniki pamiętają to, czego się nauczyły, także po ponownym uruchomieniu aplikacji.

### GPS {#gps}

![Karta GPS](images/pl/gps.webp)

Karta GPS pojawia się, gdy podłączony jest TOWER GPS Module. Pokazuje, czy odbiornik ustalił pozycję i ilu satelitów używa; po ustaleniu pozycji także współrzędne, ich dokładność, wysokość nad poziomem morza i czas z satelitów. Mapa obok działa bez internetu: państwa, rzeki, jeziora i miasta, pozycja to czerwona kropka. Przeciągnij, aby się rozejrzeć; przybliżaj przyciskami + i −, klawiszem Ctrl/⌘ z kółkiem myszy lub gestem szczypania; po przesunięciu mapy pojawia się trzeci przycisk, który przywraca pozycję na środek. Ulice pokaże przycisk **Pokaż na mapie**, który otwiera pozycję w OpenStreetMap. Pierwsze ustalenie pozycji może potrwać kilka minut i wymaga widoku nieba; po ustaleniu pozycji na module zapala się zielona dioda.

### TOWER NFC Tag {#nfc}

TOWER NFC Tag przechowuje adres internetowy. Telefon, który go dotknie, otwiera ten adres, na przykład stronę o pomieszczeniu lub urządzeniu. Karta pojawia się, gdy tag jest podłączony, i pokazuje adres zapisany na tagu. Wpisz nowy i naciśnij **Zapisz**; prefiks `https://` zostanie dodany automatycznie. Mieszczą się adresy do 240 znaków.

### TOWER Bridge Module {#bridge}

Pokazuje moduły wykryte na każdym kanale I²C (w tym Relay Module). **Identyfikuj** miga diodą na Bridge Module. **Wyszukaj ponownie** ponownie szuka modułów. Gdy podłączono więcej niż jeden Bridge Module, karta ostrzega: aplikacja odczytuje tylko jeden z nich, ten, którego dioda miga po **Identyfikuj**. Odłącz pozostałe, w przeciwnym razie odczyty z różnych zestawów mogą się wymieszać. Ta karta jest zawsze ostatnia na pulpicie.

## Dane {#data}

Pokazuje zapisane odczyty z tych samych okresów co Pulpit, od 1 godziny do 365 dni, lub z własnego zakresu jako tabelę, najnowsze na górze. Każdy wiersz to średnia z odcinka, który rośnie wraz z zakresem; jego długość podaje wiersz pod tabelą. **Eksportuj CSV** i **Eksportuj XLSX** zapisują każdy pojedynczy odczyt z wybranego zakresu; pliki XLSX używają Twojego formatu daty i czasu. Eksporty mają jeden wiersz na każdy pomiar i kanał I²C. Wykresy są na Pulpicie. Kolejny czujnik na kanale (Humidity Tag obok Climate Module) ma własne wiersze; dwie ostatnie kolumny podają czujnik i moduł.

![Dane](images/pl/data.webp)

## Alarmy {#alerts}

Dla każdej wielkości ustaw dolny limit (**Poniżej**) i górny limit (**Powyżej**). Gdy wartość opuści zakres, otrzymasz powiadomienie. Limity obowiązują na obu kanałach; gdy wielkość jest mierzona na obu, powiadomienie podaje moduł. Obowiązują też dla każdego kolejnego czujnika na kanale, a jego powiadomienie podaje jego moduł.

![Granice alarmów](images/pl/alerts.webp)

- **Histereza:** o ile wartość musi wrócić do zakresu, zanim alarm się zakończy, aby wartość bliska limitu nie wywoływała alarmów raz po raz.
- **Powtórz po:** najkrótszy czas między dwoma powiadomieniami dla tego samego limitu. Jeśli wartość wcześniej ponownie opuści zakres, powiadomienie przyjdzie po upływie tego czasu, o ile nadal będzie poza zakresem.
- **Powiadom o powrocie do normy:** informuje także, że wartość znów jest w zakresie.
- **Odłączenie urządzenia:** powiadamia, gdy przez minutę nie nadejdzie żaden pomiar.

![Jak działa histereza](diagrams/hysteresis.svg)

Na diagramie wartość rośnie powyżej limitu: alarm się zaczyna i otrzymujesz powiadomienie (czerwony dzwonek). Spadek do pasma histerezy go nie kończy. Alarm kończy się dopiero, gdy wartość spadnie poniżej pasma; jeśli włączone jest **Powiadom o powrocie do normy**, przychodzi powiadomienie (zielony dzwonek).

Przycisk **Wyślij** przy pozycji Powiadomienie testowe sprawdza, czy powiadomienia docierają. W macOS TOWER Bridge przy pierwszym uruchomieniu prosi o zgodę na powiadomienia; jeśli są wyłączone, przycisk **Wyślij** o tym informuje, a **Otwórz ustawienia** otwiera miejsce, w którym je włączysz. Ostatnie alarmy są wymienione na dole.

## Ustawienia {#settings}

- **Ogólne:** wygląd (systemowy, jasny, ciemny), język, format daty, format czasu, separator dziesiętny (kropka lub przecinek; opcja „Automatycznie” zależy od języka), jednostka temperatury, wartość obok ikony na pasku menu lub w zasobniku oraz uruchamianie przy logowaniu.
- **Pomiar:** ciśnienie na poziomie morza do szacowania wysokości oraz kanały I²C, na których szukane są czujniki (opcja „Automatycznie” używa obu). **Climate Module R1 czy tagi** ustala dla każdego kanału, jak nazywają się układy Climate Module R1: Humidity, Temperature, Lux Meter i Barometer Tag razem wyglądają dokładnie tak samo. Opcja „Automatycznie” traktuje wszystkie cztery razem jako Climate Module R1.
- **Dane:** jak długo przechowywane są odczyty i gdzie jest folder danych.
- **O aplikacji:** wersja i informacja, czy ukazała się nowsza ([Aktualizacje](#updates)).

### MQTT {#mqtt}

![Jak łączy się inne oprogramowanie](diagrams/integrations.svg)

MQTT jest domyślnie wyłączone. Po włączeniu aplikacja publikuje każdy odczyt w Twoim własnym brokerze MQTT, na przykład Mosquitto lub brokerze w Home Assistant; sama nie uruchamia brokera. Wpisz **Adres brokera**, a w razie potrzeby port, TLS i logowanie. Zmiany obowiązują od razu, a aplikacja sama łączy się ponownie, gdy broker zniknie. Stan pod przełącznikiem mówi, czy jest połączona.

Każdy odczyt jest publikowany jako wiadomość retained pod prefiksem tematów (domyślnie `tower`) z kanałem I²C na końcu: `tower/temperature/0`, `tower/humidity/0`, `tower/illuminance/0`, `tower/pressure/0` i `tower/altitude/0`. Czujniki na kanale 1 publikują na `tower/temperature/1` i tak dalej. TOWER CO2 Module publikuje na `tower/co2/0` (ppm), VOC-LP Tag na `tower/voc/0` (ppb), a TOWER GPS Module na `tower/gps/0/latitude`, `/longitude`, `/altitude` i `/satellites`. Stan przekaźnika jest publikowany na `tower/relay/0` (kanał Relay Module) jako `true`, `false` lub `null`, dopóki jest nieznany. TOWER Sensor Module publikuje na `tower/io/0/vdd` (`true` lub `false`, tylko R1.1), `tower/io/0/a` i `tower/io/0/b` (`off`, `4k7` lub `56r`) oraz, dopóki włączone jest **Odczytuj wejście C** i wejście działa, na `tower/io/0/c` (`true` dla poziomu wysokiego, `false` dla niskiego); liczba to kanał I²C modułu. `tower/status` mówi `online`, dopóki aplikacja publikuje, i `offline`, gdy przestanie. Każdy czujnik publikuje też poziom niżej, pod nazwą układu i adresu, na przykład `tower/humidity/0/sht20-40` dla Humidity Tag obok Climate Module; `tower/humidity/0` nadal podaje wartość Climate Module.

Po włączeniu **Zezwalaj na sterowanie przekaźnikiem i wyjściami** przekaźnik przyjmuje `true` lub `false` na `tower/relay/0/set` i impuls na `tower/relay/0/pulse`, a Sensor Module przyjmuje `true` lub `false` na `tower/io/0/vdd/set` oraz `off`, `4k7` lub `56r` na `tower/io/0/a/set` i `tower/io/0/b/set`.

### API i MCP {#api}

Opcjonalny lokalny serwer udostępnia REST API, metryki Prometheus i serwer MCP dla asystentów AI; domyślnie jest wyłączony. Zmiany, takie jak limity alarmów, przełączanie przekaźnika, ustawianie wyjść Sensor Module lub zapis NFC Tagu, wymagają **Zezwalaj na zmiany**. Inne komputery muszą wysyłać token dostępu pokazany w ustawieniach.

Sensor Module jest pod adresem `/api/v1/io`: `GET` odczytuje jego stan, a `PUT` ustawia `vdd`, `a` i `b`. Serwer MCP podaje go w `get_device_status`, a wyjścia ustawia narzędziem `set_io`; w metrykach Prometheus są to `tower_bridge_io_vdd`, `tower_bridge_io_pull_up` i `tower_bridge_io_input`.

### Aktualizacje {#updates}

Raz dziennie TOWER Bridge pyta GitHub o najnowszą wersję; nic więcej nie jest wysyłane. Gdy ukaże się nowsza wersja, menu na pasku menu lub w zasobniku zaczyna się od pozycji **Dostępna aktualizacja**, pulpit pokazuje baner, a powiadomienie informuje o tym raz dla każdej wersji. **Pobierz** otwiera stronę wersji z plikami i listą zmian. Aplikacja nie aktualizuje się sama.

Aby zainstalować nową wersję, zakończ TOWER Bridge z jego menu, a potem:

- **macOS:** otwórz nowy plik DMG i przeciągnij TOWER Bridge do folderu Aplikacje, zastępując starą wersję.
- **Windows:** usuń stary plik EXE i uruchom nowy. W trybie przenośnym umieść nowy EXE obok folderu `data`.
- **Linux:** usuń stary plik AppImage, nadaj nowemu prawo do uruchamiania i uruchom go.

Jeśli usuniesz stary plik przed pierwszym uruchomieniem nowego, **Uruchamiaj przy logowaniu** przejdzie na nowy. Ustawienia i historia zostaną zachowane.

Sekcja O aplikacji na końcu ustawień pokazuje wersję, wynik ostatniego sprawdzenia i przycisk **Sprawdź teraz**. Wyłącz **Sprawdzaj aktualizacje**, aby zatrzymać codzienne sprawdzanie; **Sprawdź teraz** nadal działa.

## Wiersz poleceń {#cli}

`tower-bridge-cli` to wersja tej aplikacji bez okna, do terminala lub na komputer bez środowiska graficznego, na przykład Raspberry Pi obok Bridge Module. Korzysta z tych samych ustawień i historii co ta aplikacja:

- samo `tower-bridge-cli` otwiera pulpit w terminalu: wartości z wykresami, przekaźnik, GPS, NFC, wejścia i wyjścia, dopóki podłączony jest Sensor Module, alarmy i dziennik;
- `status`, `watch`, `relay`, `io`, `gps`, `nfc` i `export` wypisują to, co pokazuje aplikacja, jako tekst albo jako JSON dla skryptów;
- `tower-bridge-cli run` robi to samo co ta aplikacja, tylko bez okna: zapisuje historię, pilnuje limitów alarmów, publikuje do MQTT i udostępnia [API](#api).

`tower-bridge-cli io` pokazuje stan Sensor Module. `io vdd true` i `io vdd false` przełączają VDD; `io a` i `io b` przyjmują `off`, `4k7` lub `56r` i wybierają pull-up.

Działa zawsze tylko jedno z nich, bo z Bridge Module może korzystać tylko jeden program. Gdy działa ta aplikacja, polecenia przechodzą przez jej serwer API, więc włącz go w części [API i MCP](#api); przełączanie przekaźnika i wyjść z wiersza poleceń wymaga **Zezwalaj na zmiany**; `watch` i pulpit pytają aplikację tylko raz na sekundę, więc krótki impuls na wejściu C może im umknąć. Pełny opis jest w pliku docs/cli.md w kodzie źródłowym.

## Rozwiązywanie problemów {#troubleshooting}

- **Urządzenie niepodłączone:** sprawdź kabel USB. Z urządzenia może jednocześnie korzystać tylko jeden program, więc zamknij inne narzędzia, które mogą go używać.
- **Działa już inny TOWER Bridge:** Bridge Module i dane tej aplikacji zajmuje `tower-bridge-cli run` albo jego pulpit. Zakończ go i uruchom aplikację ponownie.
- **Brak uprawnień (Linux):** zainstaluj [regułę udev](#install) i podłącz urządzenie ponownie.
- **Nie znaleziono czujników:** sprawdź, czy moduły i tagi są dobrze osadzone, i naciśnij **Wyszukaj ponownie**. Pozostaw kanały I²C na „Automatycznie” lub ustaw kanał, do którego są podłączone.
- **Dwa urządzenia pod jednym adresem I²C:** Lux Meter Tag lub Barometer Tag na tym samym kanale co Climate Module używa tego samego adresu co czujnik modułu i oba podają zniekształcone wartości. Przełóż tag na drugi kanał. Humidity Tag i Temperature Tag mogą zostać obok Climate Module R2.
- **Stan przekaźnika nieznany:** przełącz przekaźnik raz przyciskiem Aktywuj TRUE lub Aktywuj FALSE.
- **Wejście C nie pokazuje poziomu (Linux):** uwaga pod **Odczytuj wejście C** brzmi „Wejście C wymaga bezpośredniego dostępu do Bridge Module przez USB HID (w Linuksie bez sterownika hid_ft260).” Sterownik jądra hid_ft260 zajmuje Bridge Module i aplikacja nie może przez niego odczytać wejścia. Wyładuj sterownik teraz poleceniem `sudo modprobe -r hid_ft260` i zablokuj jego ładowanie, aby nie został załadowany ponownie (opis w docs/linux.md w kodzie źródłowym), a potem podłącz Bridge Module ponownie; wyjścia działają w międzyczasie.
- **Brak powiadomień:** zezwól na powiadomienia dla TOWER Bridge w ustawieniach systemu i użyj **Wyślij** przy pozycji Powiadomienie testowe.

## O aplikacji {#about}

TOWER Bridge to oprogramowanie open source na licencji MIT, © HARDWARIO a.s. Dokumentacja platformy TOWER jest na [docs.hardwario.com/tower](https://docs.hardwario.com/tower/); sprzęt kupisz w [sklepie internetowym HARDWARIO](https://www.hardwario.store/).

TOWER Bridge zawiera oprogramowanie, czcionki, ikony i dane mapowe innych autorów; ich licencje są w części [Licencje stron trzecich](#notices).
