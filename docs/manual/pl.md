# Instrukcja aplikacji TOWER Bridge

TOWER Bridge pokazuje odczyty z modułu HARDWARIO TOWER Climate Module i tagów czujników TOWER podłączonych przez TOWER Bridge Module, przechowuje ich historię i przełącza TOWER Relay Module. Instrukcja opisuje wersję {version}.

## Wprowadzenie {#introduction}

Potrzebujesz:

- **TOWER Bridge Module** podłączonego do komputera przez USB.
- **TOWER Climate Module** (rewizja R1 lub R2) do pomiaru temperatury, wilgotności względnej, natężenia oświetlenia i ciśnienia atmosferycznego.
- Opcjonalnie tagi czujników TOWER, same lub obok Climate Module:
  - **TOWER Humidity Tag** (z układem HTS221, HDC2080, SHT20 lub SHT30, który aplikacja pokazuje po jego nazwie)
  - **TOWER Temperature Tag**
  - **TOWER Lux Meter Tag**
  - **TOWER Barometer Tag**
- Opcjonalnie **TOWER Relay Module**, przekaźnika bistabilnego, którym sterujesz z aplikacji.
- Opcjonalnie **TOWER NFC Tag**, który przekazuje wybrany przez Ciebie adres internetowy telefonowi, który go dotknie.
- Opcjonalnie **TOWER CO2 Module** (dwutlenek węgla), **TOWER VOC-LP Tag** lub **TOWER VOC Tag** (lotne związki organiczne) i **TOWER GPS Module** (pozycja).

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

Ikona pokazuje bieżącą wartość wielkości wybranej w ustawieniach. Jej menu otwiera pulpit, wyświetla wszystkie odczyty i stan połączenia, włącza i wyłącza **Uruchamiaj przy logowaniu** oraz MQTT i zamyka aplikację. Po zamknięciu okna pulpitu aplikacja działa dalej. Gdy wielkość mierzy kilka czujników, na obu kanałach albo obok siebie na jednym, na przykład Climate Module i Humidity Tag, każdy ma własny wiersz, najpierw kanał 0: wiersz pierwszego czujnika to po prostu *Temperatura*, pozostałe dodają swój moduł, na przykład *Temperatura (Humidity Tag)*. Gdy ukaże się nowsza wersja TOWER Bridge, menu zaczyna się od pozycji **Dostępna aktualizacja**, która otwiera jej stronę pobierania ([Aktualizacje](#updates)).

## Pulpit {#dashboard}

Pulpit pokazuje Relay Module, ostatnią wartość każdej wielkości z wykresem, karty TOWER NFC Tag i TOWER GPS Module, gdy są podłączone, oraz TOWER Bridge Module. **Zwiń** na dole panelu bocznego zwija go do ikon; strzałka w tym samym miejscu rozwija go z powrotem. Panel lub linię ma tylko to, co jest teraz podłączone; odczyty modułu odłączonego w międzyczasie pozostają na stronie Dane. **Ostatnia aktualizacja** u góry mówi, kiedy wykonano ostatni pomiar. Obok **Interwał** określa, jak często czujniki wykonują pomiar, od 5 sekund do 3 minut (domyślnie 20 sekund).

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

Gdy ta sama wielkość jest mierzona na obu kanałach, na przykład temperaturę mierzą Climate Module i Humidity Tag, jej panel pokazuje obie wartości, dla każdego kanału linię we własnym kolorze, a pod wykresem dla każdego z nich wiersz z min, średnią i max. Kolorowa kropka na początku wiersza wybiera kolor jego linii, a nagłówki kolumn włączają i wyłączają linie min, średniej i max. Kliknięcie nazwy wiersza, na przykład *Humidity Tag*, ukrywa jego linię na wykresie; wiersz robi się szary, a kolejne kliknięcie przywraca linię. Jedna linia zawsze zostaje. Tak samo jest z kilkoma czujnikami jednej wielkości na jednym kanale, na przykład z Humidity Tag lub Temperature Tag obok Climate Module: każdy ma własną linię w kolorze, którego nie używa żaden kanał. Ukryta linia takiego czujnika wraca po zamknięciu okna.

![Panel z dwoma źródłami](images/pl/chart.webp)

### Relay Module {#relay}

![Panel Relay Module](images/pl/relay.webp)

Przekaźnik jest bistabilny, więc utrzymuje położenie bez zasilania. Jego stan to **TRUE** (zielona dioda na module) lub **FALSE** (czerwona dioda). Po zaniku zasilania aplikacja nie zna położenia; stan jest **Nieznany**, dopóki raz nie przełączysz przekaźnika.

![Stany przekaźnika](diagrams/relay-states.svg)

- **Aktywuj TRUE** i **Aktywuj FALSE** przełączają przekaźnik.
- **Impuls TRUE** i **Impuls FALSE** przełączają do danego stanu na czas ustawiony w polu **Czas impulsu** (od 0,5 s do 1 godziny, domyślnie 2 s), a potem z powrotem. Przycisk wypełnia się w trakcie impulsu. Ponowne kliknięcie kończy impuls wcześniej.

![Impuls do stanu TRUE](diagrams/relay-pulse.svg)

### CO₂, eCO₂ i VOC {#air}

Panele CO₂ i VOC pojawiają się, gdy podłączony jest TOWER CO2 Module, VOC-LP Tag lub VOC Tag.

- **CO₂** w ppm. Pierwsza wartość pojawia się około minuty po uruchomieniu, gdy moduł ładuje kondensator; potem jest mierzona przy każdym pomiarze, najwyżej co 16 sekund. Wartość jest odfiltrowana z szumu i skorygowana o ciśnienie powietrza z barometru, jeśli jest podłączony. Czujnik co 8 dni sam koryguje swoją linię bazową, dlatego czasem przewietrz pomieszczenie; po nowym uruchomieniu wartości stabilizują się w ciągu kilku dni.
- **VOC** (lotne związki organiczne łącznie) w ppb. VOC-LP Tag mierzy co 30 sekund, a pierwsze wartości pojawiają się po około pięciu minutach rozgrzewania; VOC Tag mierzy co sekundę, a pierwsza wartość pojawia się po około 15 sekundach. Z czujnikiem wilgotności na tym samym kanale wartość jest korygowana o wilgotność.
- **eCO₂** w ppm, tylko z VOC Tag: szacunek CO₂ na podstawie VOC, a nie pomiar CO₂.

Oba czujniki pamiętają to, czego się nauczyły, także po ponownym uruchomieniu aplikacji.

### GPS {#gps}

![Karta GPS](images/pl/gps.webp)

Karta GPS pojawia się, gdy podłączony jest TOWER GPS Module. Pokazuje, czy odbiornik ustalił pozycję i ilu satelitów używa; po ustaleniu pozycji także współrzędne, ich dokładność, wysokość nad poziomem morza i czas z satelitów. Mapa obok działa bez internetu: państwa, rzeki, jeziora i miasta, pozycja to czerwona kropka. Przeciągnij, aby się rozejrzeć; przybliżaj przyciskami + i −, klawiszem Ctrl/⌘ z kółkiem myszy lub gestem szczypania; po przesunięciu mapy pojawia się trzeci przycisk, który przywraca pozycję na środek. Ulice pokaże przycisk **Pokaż na mapie**, który otwiera pozycję w OpenStreetMap. Pierwsze ustalenie pozycji może potrwać kilka minut i wymaga widoku nieba; po ustaleniu pozycji na module zapala się zielona dioda.

### TOWER NFC Tag {#nfc}

TOWER NFC Tag przechowuje adres internetowy. Telefon, który go dotknie, otwiera ten adres, na przykład stronę o pomieszczeniu lub urządzeniu. Karta pojawia się, gdy tag jest podłączony, i pokazuje adres zapisany na tagu. Wpisz nowy i naciśnij **Zapisz**; prefiks `https://` zostanie dodany automatycznie. Mieszczą się adresy do 240 znaków. Tag bez formatu NDEF zostanie sformatowany przy pierwszym zapisie; karta o tym informuje. Dla [pulpitu w telefonie](#phone) naciśnij **Zapisz link do pulpitu**: tag otrzyma link z tokenem tylko do odczytu, a telefony w tej samej sieci otworzą z niego pulpit. W polu przed przyciskiem wpisz adres, pod którym telefony znajdą ten komputer; gdy zostanie puste, użyty zostanie adres podany pod nim. W **Pulpit w telefonie pokazuje** wybierz **Wszystkie wartości** albo **Tylko wybrane** i zaznacz mierzone wartości, które ma pokazać pulpit. **Użyj tokenu** umieszcza w linku token tylko do odczytu; aby zapisać link bez niego, włącz **Pulpit bez tokenu** w Ustawieniach, API i MCP. Przycisk działa, gdy włączone są **Włącz serwer API** i **Zezwalaj na dostęp z sieci**. Gdy aplikacja śledzi zdalny bridge, link prowadzi do pulpitu tamtego komputera, z jego adresem i tokenem tylko do odczytu; zdalny bridge potrzebuje do tego **Zezwalaj na zmiany**.

### TOWER Bridge Module {#bridge}

Pokazuje moduły wykryte na każdym kanale I²C (w tym Relay Module). TOWER LCD Module i TOWER Sensor Module są na liście z dopiskiem **nieobsługiwany**: aplikacja je wykrywa, ale z nich nie korzysta. **Identyfikuj** miga diodą na Bridge Module. **Wyszukaj ponownie** ponownie szuka modułów. Gdy podłączono więcej niż jeden Bridge Module, karta ostrzega: aplikacja odczytuje tylko jeden z nich, ten, którego dioda miga po **Identyfikuj**. Odłącz pozostałe, w przeciwnym razie odczyty z różnych zestawów mogą się wymieszać. Ta karta jest zawsze ostatnia na pulpicie.

## Dane {#data}

Pokazuje zapisane odczyty z tych samych okresów co Pulpit, od 1 godziny do 365 dni, lub z własnego zakresu jako tabelę, najnowsze na górze. Każdy wiersz to średnia z odcinka, który rośnie wraz z zakresem; jego długość podaje wiersz pod tabelą. **Eksportuj CSV** i **Eksportuj XLSX** zapisują każdy pojedynczy odczyt z wybranego zakresu; pliki XLSX używają Twojego formatu daty i czasu. Pliki XLSX podają każdy czas dwukrotnie, lokalny i w UTC (kolumna **Czas (UTC)**), dzięki czemu godzinę powtarzającą się przy końcu czasu letniego można rozróżnić; w CSV kolumna `timestamp` zawiera przesunięcie względem UTC. Eksporty mają jeden wiersz na każdy pomiar i kanał I²C oraz jeden na każdy pomiar dodatkowego czujnika na kanale (Humidity Tag obok Climate Module), który nazywa ostatnia kolumna. Wykresy są na Pulpicie. Gdy aplikacja śledzi [zdalny bridge](#remote-bridge), tabela, wykresy, ostatnie alarmy i oba eksporty pochodzą z drugiego komputera; pliki CSV są zapisywane tak, jak on je zapisuje, z temperaturą w jednostce ustawionej tam.

![Dane](images/pl/data.webp)

## Alarmy {#alerts}

Dla każdej wielkości ustaw dolny limit (**Poniżej**) i górny limit (**Powyżej**). Gdy wartość opuści zakres, otrzymasz powiadomienie. Limity obowiązują na obu kanałach; gdy wielkość jest mierzona na obu, powiadomienie podaje moduł.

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
- **Bridge:** bridge na innych komputerach, które aplikacja może śledzić, każdy z własną nazwą ([Zdalny bridge](#remote-bridge)). Bridge Module podłączony do tego komputera nie wymaga ustawień.
- **Pomiar:** ciśnienie na poziomie morza do szacowania wysokości oraz kanały I²C, na których szukane są czujniki (opcja „Automatycznie” używa obu).
- **Dane:** jak długo przechowywane są odczyty i gdzie jest folder danych.
- **O aplikacji:** wersja i informacja, czy ukazała się nowsza ([Aktualizacje](#updates)).

### Zdalny bridge {#remote-bridge}

Bridge Module może być też podłączony do innego komputera, na przykład Raspberry Pi, na którym działa `tower-bridge-cli run` ([Wiersz poleceń](#cli)). Zatrzymaj tam `run` i włącz jego serwer API z dostępem z sieci i ze zmianami: `tower-bridge-cli config set api.enabled true` i to samo z `api.allow_lan` oraz `api.allow_control`. Zmiany pozwalają tej aplikacji przełączać przekaźnik, zapisywać NFC Tag i zmieniać limity alarmów. Token dostępu wypisze `tower-bridge-cli config get api.token`. Potem uruchom `run` ponownie.

W tej aplikacji otwórz Ustawienia, w części Bridge kliknij **Dodaj bridge** i wypełnij pola **Nazwa** (na przykład Biuro), **Adres** (na przykład `raspberrypi.local`, z `:port`, jeśli to nie 8180) oraz **Token dostępu**. Dodanie nie przełącza na nowy bridge: wybierz go w menu u góry panelu bocznego, gdzie **Ten komputer** oznacza Bridge Module podłączony tutaj. **Znalezione w sieci** w części Bridge pokazuje komputery, których serwer API ogłasza się w sieci (zob. [API i MCP](#api)); wybór jednego dodaje go jako nowy bridge z jego adresem IP i portem, więc wpisz jego token dostępu. Adres IP może się zmienić, gdy router przydzieli nowy; nazwa taka jak raspberrypi.local pozostaje ważna. Pulpit, przekaźnik, GPS, NFC i alarmy działają wtedy tak samo jak z Bridge Module przy tym komputerze, a po zerwaniu połączenia aplikacja sama połączy się ponownie. Historię zapisuje, limitów alarmów pilnuje i do MQTT publikuje ten drugi komputer: limity zmienione tutaj zapisują się tam, interwał pomiaru ustawia się tam, a części Pomiar, MQTT oraz API i MCP są tutaj ukryte.

Dodaj jeden bridge dla każdego komputera, na przykład Biuro i Magazyn. Aplikacja śledzi tylko wybrany bridge; jego nazwa jest na początku powiadomień, w menu na pasku menu lub w zasobniku oraz pod tytułem strony Alarmy. Nazwa nie może być pusta ani taka sama jak nazwa innego bridge'a. **Usuń** od razu i bez pytania usuwa bridge z listy; jeśli był wybrany, aplikacja wraca do tego komputera. Wybór zostaje zachowany po ponownym uruchomieniu aplikacji.

Aby połączenie było szyfrowane, przed uruchomieniem `run` wpisz tam jeszcze `tower-bridge-cli config set api.tls true`; jego log i `tower-bridge-cli status` pokażą wtedy odcisk certyfikatu (SHA-256). Tutaj włącz **Szyfrowane połączenie (HTTPS)** i wklej ten odcisk w polu **Odcisk certyfikatu**. Aplikacja połączy się tylko ze zdalnym bridge'em, którego certyfikat do niego pasuje, a innemu nie wyśle nic, nawet tokenu. Jeśli certyfikat później się zmieni (tam usunięty i utworzony ponownie), Pulpit zgłasza, że się nie zgadza, dopóki nie wkleisz nowego odcisku; jeśli nikt go nie wymienił, ktoś może podsłuchiwać połączenie.

Bez HTTPS token i dane są przesyłane bez szyfrowania, więc wtedy używaj zdalnego bridge'a tylko w sieci, której ufasz. Połączenie zaszyfruje też VPN, taki jak Tailscale lub WireGuard, i dosięgnie zdalnego bridge'a również spoza sieci lokalnej; adresem jest wtedy jego adres w VPN. Dopóki aplikacja śledzi zdalny bridge, nie działa w niej serwer API, więc polecenia `tower-bridge-cli` na tym komputerze kończą się kodem wyjścia 3.

### MQTT {#mqtt}

![Jak łączy się inne oprogramowanie](diagrams/integrations.svg)

MQTT jest domyślnie wyłączone. Po włączeniu aplikacja publikuje każdy odczyt w Twoim własnym brokerze MQTT, na przykład Mosquitto lub brokerze w Home Assistant; sama nie uruchamia brokera. Wpisz **Adres brokera**, a w razie potrzeby port, TLS i logowanie. Zmiany obowiązują od razu, a aplikacja sama łączy się ponownie, gdy broker zniknie. Stan pod przełącznikiem mówi, czy jest połączona.

Każdy odczyt jest publikowany jako wiadomość retained pod prefiksem tematów (domyślnie `tower`) z kanałem I²C na końcu: `tower/temperature/0`, `tower/humidity/0`, `tower/illuminance/0`, `tower/pressure/0` i `tower/altitude/0`. Czujniki na kanale 1 publikują na `tower/temperature/1` i tak dalej. TOWER CO2 Module publikuje na `tower/co2/0` (ppm), VOC-LP Tag lub VOC Tag na `tower/voc/0` (ppb), VOC Tag także na `tower/eco2/0` (ppm), a TOWER GPS Module na `tower/gps/0/latitude`, `/longitude`, `/altitude` i `/satellites`. Stan przekaźnika jest publikowany na `tower/relay/0` (kanał Relay Module) jako `true`, `false` lub `null`, dopóki jest nieznany. `tower/status` mówi `online`, dopóki aplikacja publikuje, i `offline`, gdy przestanie. Dodatkowy czujnik wielkości na kanale, na przykład Humidity Tag obok Climate Module, publikuje poziom niżej z numerem od 1: `tower/humidity/0/1`. `tower/humidity/0` zachowuje wartość Climate Module. Numery idą według kolejności układów i ich adresów, więc przesuwają się, gdy dojdzie lub zniknie czujnik wcześniejszy w tej kolejności.

Po włączeniu **Zezwalaj na sterowanie przekaźnikiem** przekaźnik przyjmuje `true` lub `false` na `tower/relay/0/set` i impuls na `tower/relay/0/pulse`.

### API i MCP {#api}

Opcjonalny lokalny serwer udostępnia REST API, metryki Prometheus i serwer MCP dla asystentów AI; domyślnie jest wyłączony. Zmiany, takie jak limity alarmów, przełączanie przekaźnika lub zapis NFC Tagu, wymagają **Zezwalaj na zmiany**. Inne komputery muszą wysyłać token dostępu pokazany w ustawieniach. **Token tylko do odczytu** może tylko odczytywać bieżące wartości, historię i alarmy; **Nowy** go zastępuje i kończy dostęp starego. Przy włączonym **HTTPS** muszą też łączyć się przez HTTPS; ustawienia pokazują odcisk certyfikatu (SHA-256), który wklej w Ustawieniach, Bridge na komputerze, który łączy się tutaj. Certyfikat leży w folderze danych jako `api-cert.pem` i `api-key.pem`; aby uzyskać nowy, usuń oba pliki i wyłącz oraz włącz serwer API. Z opcją **Ogłaszaj w sieci** (domyślnie włączona) i **Zezwalaj na dostęp z sieci** inne komputery w sieci znajdą ten serwer w ustawieniach Bridge pod Znalezione w sieci.

### Pulpit w telefonie {#phone}

Telefon w tej samej sieci może pokazać bieżące wartości i wykresy w przeglądarce, bez aplikacji. W ustawieniach włącz opcje **Włącz serwer API** i **Zezwalaj na dostęp z sieci**, a w telefonie otwórz `http://<adres tego komputera>:8180/#t=<token>`, wstawiając po `#t=` **Token tylko do odczytu** z ustawień. Z `?metrics=temperature,humidity` po `/` strona pokazuje tylko te wartości. Strona tylko odczytuje: pokazuje wartości, wykresy z wybranego zakresu i aktywne alarmy, w języku oraz w jasnym lub ciemnym trybie telefonu. Jednocześnie może być otwarta najwyżej na 6 stronach, z jednego telefonu najwyżej na 2. Każdy, kto dotknie tagu lub zobaczy link, może w tej sieci odczytać wartości. Link z wybranymi wartościami określa tylko, co pokazuje strona: jego token może odczytać także pozostałe. **Nowy** przy tokenie tylko do odczytu kończy wszystkie linki ze starym tokenem, więc potem zapisz link do pulpitu na tagu ponownie. Z włączoną opcją **Pulpit bez tokenu** każdy w tej sieci otworzy stronę bez tokenu, a karta NFC może zapisać link bez niego. Bez tokenu pulpit otwiera się tylko przez adres IP, nazwę `.local` lub nazwę komputera bez domeny. Taka strona tylko odczytuje, jak token tylko do odczytu; reszta API, `/metrics` i MCP nadal wymagają tokenu. Nie ma czego odnawiać ani odwoływać: wyłączenie opcji zamyka stronę dla telefonów bez tokenu. Z włączonym **HTTPS** link zaczyna się od `https://`, a przeglądarka telefonu ostrzega, że połączenie nie jest prywatne, bo ten komputer sam utworzył swój certyfikat. Otwórz szczegóły certyfikatu i porównaj początek i koniec jego odcisku SHA-256, na przykład pierwsze i ostatnie cztery pary znaków, z odciskiem w ustawieniach w sekcji API i MCP. Kontynuuj tylko wtedy, gdy się zgadzają. Bez HTTPS połączenie to nieszyfrowane HTTP, więc używaj go tylko w zaufanej sieci. Po otwarciu strona usuwa token z adresu, więc zakładka lub ikona na ekranie głównym utworzona z otwartej strony nie działa: otwórz ponownie pierwotny link. Ten link może przenosić NFC Tag, zobacz [TOWER NFC Tag](#nfc). Telefony otwierają adres zapisany na tagu, więc nadaj temu komputerowi stały adres lub zarezerwuj jego adres w ustawieniach DHCP routera. Nazwy kończące się na `.local` nie działają niezawodnie w Androidzie.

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

- samo `tower-bridge-cli` otwiera pulpit w terminalu: wartości z wykresami, przekaźnik, GPS, NFC, alarmy i dziennik;
- `status`, `watch`, `relay`, `gps`, `nfc` i `export` wypisują to, co pokazuje aplikacja, jako tekst albo jako JSON dla skryptów;
- `tower-bridge-cli run` robi to samo co ta aplikacja, tylko bez okna: zapisuje historię, pilnuje limitów alarmów, publikuje do MQTT i udostępnia [API](#api).

Działa zawsze tylko jedno z nich, bo z Bridge Module może korzystać tylko jeden program. Gdy działa ta aplikacja, polecenia przechodzą przez jej serwer API, więc włącz go w części [API i MCP](#api); przełączanie przekaźnika z wiersza poleceń wymaga **Zezwalaj na zmiany**. Pełny opis jest w pliku docs/cli.md w kodzie źródłowym.

## Rozwiązywanie problemów {#troubleshooting}

- **Urządzenie niepodłączone:** sprawdź kabel USB. Z urządzenia może jednocześnie korzystać tylko jeden program, więc zamknij inne narzędzia, które mogą go używać.
- **Działa już inny TOWER Bridge:** Bridge Module i dane tej aplikacji zajmuje `tower-bridge-cli run` albo jego pulpit. Zakończ go i uruchom aplikację ponownie.
- **Zdalny bridge niedostępny:** sprawdź **Adres**, czy drugi komputer jest włączony i czy działa na nim `tower-bridge-cli run` z włączonymi `api.enabled` i `api.allow_lan` ([Zdalny bridge](#remote-bridge)).
- **Zdalny bridge odrzucił token:** wypisz go ponownie na drugim komputerze poleceniem `tower-bridge-cli config get api.token` i wklej w pole **Token dostępu**.
- **Zdalny bridge nie pozwala na zmiany:** zatrzymaj tam `run`, wykonaj `tower-bridge-cli config set api.allow_control true` i uruchom `run` ponownie.
- **Brak uprawnień (Linux):** zainstaluj [regułę udev](#install) i podłącz urządzenie ponownie.
- **Nie znaleziono czujników:** sprawdź, czy moduły i tagi są dobrze osadzone, i naciśnij **Wyszukaj ponownie**. Pozostaw kanały I²C na „Automatycznie” lub ustaw kanał, do którego są podłączone.
- **Dwa urządzenia pod jednym adresem I²C:** Lux Meter Tag lub Barometer Tag na tym samym kanale co Climate Module używa adresu czujnika modułu i oba podają błędne wartości. Podłącz tag do drugiego kanału. Humidity Tag i Temperature Tag mogą zostać obok Climate Module R2. W ciągu minuty od podłączenia (dla tagu dodanego później w ciągu 10 minut) aplikacja ostrzega komunikatem **Dwa urządzenia pod jednym adresem I²C**, który podaje czujnik i kanał, na który przełożyć tag.
- **Stan przekaźnika nieznany:** przełącz przekaźnik raz przyciskiem Aktywuj TRUE lub Aktywuj FALSE.
- **Brak powiadomień:** zezwól na powiadomienia dla TOWER Bridge w ustawieniach systemu i użyj **Wyślij** przy pozycji Powiadomienie testowe.

## O aplikacji {#about}

TOWER Bridge to oprogramowanie open source na licencji MIT, © HARDWARIO a.s. Dokumentacja platformy TOWER jest na [docs.hardwario.com/tower](https://docs.hardwario.com/tower/); sprzęt kupisz w [sklepie internetowym HARDWARIO](https://www.hardwario.store/).

TOWER Bridge zawiera oprogramowanie, czcionki, ikony i dane mapowe innych autorów; ich licencje są w części [Licencje stron trzecich](#notices).
