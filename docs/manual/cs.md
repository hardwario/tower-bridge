# Návod k aplikaci TOWER Bridge

TOWER Bridge zobrazuje hodnoty z modulu HARDWARIO TOWER Climate Module a senzorových tagů TOWER připojených přes TOWER Bridge Module, ukládá jejich historii a ovládá TOWER Relay Module. Návod popisuje verzi {version}.

## Úvod {#introduction}

Potřebujete:

- **TOWER Bridge Module** připojený k počítači přes USB.
- **TOWER Climate Module** (revize R1 nebo R2) pro teplotu, relativní vlhkost, osvětlení a atmosférický tlak.
- Volitelně senzorové tagy TOWER, samostatně nebo vedle Climate Module:
  - **TOWER Humidity Tag**
  - **TOWER Temperature Tag**
  - **TOWER Lux Meter Tag**
  - **TOWER Barometer Tag**
- Volitelně **TOWER Relay Module**, bistabilní relé, které ovládáte z aplikace.
- Volitelně **TOWER NFC Tag**, který telefonu, jenž se ho dotkne, předá webovou adresu podle vaší volby.
- Volitelně **TOWER CO2 Module** (oxid uhličitý), **TOWER VOC-LP Tag** (těkavé organické látky) a **TOWER GPS Module** (poloha).
- Volitelně **TOWER Sensor Module**, jehož spínané napájecí napětí a pull-up rezistory ovládáte z aplikace a jehož vstup C aplikace umí číst ([Sensor Module](#sensor-module)).

Aplikace běží v řádku nabídek (macOS) nebo v oznamovací oblasti (Windows, Linux). Měří i se zavřeným oknem.

## První kroky {#getting-started}

### Instalace {#install}

- **macOS:** otevřete soubor DMG a přetáhněte TOWER Bridge do složky Aplikace.
- **Windows:** spusťte soubor EXE. Instalace není potřeba; okno používá WebView2, který je součástí Windows 11.
- **Linux:** nastavte souboru AppImage právo ke spuštění a spusťte ho. Nainstalujte pravidlo udev z projektu, aby aplikace mohla otevřít zařízení bez práv správce.

### Připojení hardwaru {#connect}

Zasuňte Climate Module, případně i Relay Module, do Bridge Module a připojte ho přes USB. Aplikace moduly najde během několika sekund. Když moduly vyměníte za běhu aplikace, stiskněte na Nástěnce **Hledat znovu**.

![Jak se hardware zapojuje](diagrams/hardware.svg)

Relay Module a tagy jsou volitelné, proto mají přerušovaný obrys.

Bridge Module má dva kanály I²C a senzory mohou být na obou, například Climate Module uvnitř na kanálu 0 a tagy venku na kanálu 1. Aplikace hledá na obou kanálech a tag připojený za běhu najde do minuty.

### Řádek nabídek a oznamovací oblast {#tray}

Ikona ukazuje aktuální hodnotu veličiny zvolené v nastavení. Její nabídka otevírá nástěnku, vypisuje všechny hodnoty a stav připojení, zapíná a vypíná **Spouštět po přihlášení** a MQTT a ukončuje aplikaci. Zavřením okna nástěnky aplikace běží dál. Když se veličina měří na obou kanálech, nabídka ukazuje obě hodnoty, kanál 0 jako první. Když vyjde novější verze TOWER Bridge, nabídka začíná položkou **Dostupná aktualizace**, která otevře její stránku ke stažení ([Aktualizace](#updates)).

## Nástěnka {#dashboard}

Nástěnka ukazuje Relay Module, poslední hodnotu každé veličiny s grafem, karty TOWER NFC Tag, TOWER GPS Module a TOWER Sensor Module (Vstupy a výstupy), pokud jsou připojené, a TOWER Bridge Module. **Sbalit** dole v postranním panelu ho sbalí na ikony; šipka na stejném místě ho zase rozbalí. Panel nebo čáru má jen to, co je právě připojené; hodnoty modulu, který byl mezitím odpojen, zůstávají na stránce Data. **Poslední aktualizace** nahoře říká, kdy proběhlo poslední měření. Vedle ní **Interval** určuje, jak často se senzory měří, od 5 sekund do 3 minut (ve výchozím stavu 20 sekund).

![Nástěnka](images/cs/dashboard.webp)

### Grafy {#charts}

![Části panelu s grafem](diagrams/chart-card.svg)

1. **Barva:** vybírá barvu čáry.
2. **Zdroj dat:** najeďte na ikonu ⓘ a uvidíte modul, kanál I²C, adresu a senzor, ze kterého hodnoty pocházejí.
3. **Obnovení:** vrátí zvolené časové období.
4. **Maximalizace:** zvětší graf; dalším stisknutím nebo klávesou <kbd>Esc</kbd> ho vrátíte.
5. **Přesun:** přetáhněte panel na nové místo; pořadí se zapamatuje.
6. **Graf:** najeďte na něj a uvidíte přesnou hodnotu a čas.
7. **Min, průměr, max:** pro zobrazený úsek. Kliknutím zobrazíte nebo skryjete jejich čáru v grafu.

Časové období vyberte nad grafy, od 1 hodiny do 365 dní. Všechny grafy na stránce se posouvají společně.

| Akce | Jak na to |
|---|---|
| Posun | Táhněte graf doleva nebo doprava |
| Přiblížení | <kbd>Ctrl</kbd> + kolečko (na macOS <kbd>⌘</kbd> + kolečko), nebo gesto na touchpadu |
| Přiblížení úseku | <kbd>Shift</kbd> + tažení |
| Návrat na časové období | Ikona obnovení (4) |

Červený okraj nahoře na panelu znamená, že hodnota je mimo limity upozornění; v grafu je oblast za limitem podbarvená světle červeně.

Když se stejná veličina měří na obou kanálech, například teplotu měří Climate Module i Humidity Tag, panel ukazuje obě hodnoty, pro každý kanál čáru ve vlastní barvě a pod grafem pro každý z nich řádek s min, průměrem a max. Barevná tečka na začátku řádku vybírá barvu jeho čáry a záhlaví sloupců zapínají a vypínají čáry min, průměru a max. Kliknutím na název řádku, například *Humidity Tag*, jeho čáru v grafu skryjete; řádek zešedne a další kliknutí čáru vrátí. Jedna čára zůstává vždy. Stejně tak když jednu veličinu měří několik senzorů na jednom kanálu, například Humidity Tag nebo Temperature Tag vedle Climate Module: každý má vlastní čáru pojmenovanou podle svého modulu.

![Panel se dvěma zdroji](images/cs/chart.webp)

### Relay Module {#relay}

![Panel Relay Module](images/cs/relay.webp)

Relé je bistabilní, takže si polohu drží i bez napájení. Jeho stav je **TRUE** (zelená LED na modulu) nebo **FALSE** (červená LED). Po výpadku napájení aplikace polohu nezná; stav je **Neznámý**, dokud relé jednou nepřepnete.

![Stavy relé](diagrams/relay-states.svg)

- **Aktivovat TRUE** a **Aktivovat FALSE** relé přepnou.
- **Impulz TRUE** a **Impulz FALSE** přepnou do daného stavu na dobu nastavenou v poli **Délka impulzu** (0,5 s až 1 hodina, výchozí 2 s) a pak zpět. Tlačítko se během impulzu vyplňuje. Dalším kliknutím impulz předčasně ukončíte.

![Impulz do stavu TRUE](diagrams/relay-pulse.svg)

### Sensor Module {#sensor-module}

![Karta Vstupy a výstupy](images/cs/io.webp)

Karta **Vstupy a výstupy** se objeví, když je připojený TOWER Sensor Module. Aplikace sama pozná jeho revizi (R1.0 nebo R1.1) a používá první Sensor Module, který najde. Přes Bridge Module dosáhne na tři věci:

- **VDD** zapíná a vypíná napájecí napětí na svorce 3, například pro senzor připojený k modulu. Tento spínač má jen revize R1.1.
- **A** a **B** vybírají pro svou svorku pull-up rezistor: **Vypnuto**, 4,7 kΩ nebo 56 Ω. Na jedné svorce nikdy nejsou zapnuté oba rezistory zároveň, takže výběr jednoho druhý vypne.
- **C** ukazuje úroveň na svorce C, **Vysoká** nebo **Nízká**, jakmile zapnete **Číst vstup C** (viz Vstup C níže).

Ukazuje se jen aktuální stav: neukládá se do historie a nemá graf. Stav hlásí i [MQTT](#mqtt), [API](#api) a [příkazová řádka](#cli); přes ně lze také nastavit výstupy. Výstupy jsou statické, ne impulzy jako u relé, proto po ukončení aplikace zůstanou, jak jste je nastavili.

**Co nefunguje.** Svorky A a B se přes Bridge Module nedají číst, ani jako digitální, ani jako analogové vstupy, a 1-Wire není dostupný: A a B vedou na piny P4 a P5 konektoru modulu a Bridge Module tyto dva piny nepropojuje. Převodníky pro analogové vstupy a 1-Wire jsou na Core Module, takže čtení svorek A a B, analogové hodnoty a 1-Wire vyžadují Core Module místo Bridge Module. Karta to říká v poznámce, která je vidět vždy.

**Svorky.** U revize R1.1 mají svorky tento význam:

| Svorka | Signál | Poznámka |
|---|---|---|
| 1 | A | Aplikace přepíná její pull-up. |
| 2 | GND | Zem. |
| 3 | VDD | Napájecí napětí, zapnuté jen když je zapnuté **VDD**. |
| 4 | GND nebo C | Při dodání zem; vstup C po úpravě popsané níže. |
| 5 | B | Stejné jako A. |

Revize R1.0 má svorky A, GND, GND a B: nemá spínané VDD ani svorku C.

**Vstup C.** Svorka 4 je při dodání zem, protože ji se zemí spojuje rezistor R20 (0 Ω). Chcete-li ji používat jako svorku C, odstraňte R20 a místo něj osaďte jako R21 rezistor 0 Ω. Pak platí:

- Svorka C potřebuje pull-up (nebo zdroj, který vedení řídí do vysoké i nízké úrovně). Pin Bridge Module nemá vlastní pull-up ani pull-down, takže nezapojené vedení ukazuje náhodné úrovně. Proto je **Číst vstup C** ve výchozím stavu vypnuté; zapněte ho, jen když je svorka C zapojená.
- Aplikace musí k Bridge Module přistupovat přímo přes USB HID. Na Linuxu nesmí ovladač jádra hid_ft260 Bridge Module převzít; jak na to, je v souboru docs/linux.md ve zdrojovém kódu; převezme-li ho ovladač přesto, karta to oznámí (viz [Řešení potíží](#troubleshooting)). Výstupy fungují tak i tak.
- Aplikace vstup kontroluje každých 25 ms, takže se změna ukáže 25 až 50 ms po hraně a impulz kratší než zhruba 50 ms může uniknout. Po dobu přepínání cívky relé (asi třetina sekundy), hledání modulů (jednou za minutu, nebo každé 2 sekundy, dokud není připojen žádný senzor, a po **Hledat znovu**), zápisu do NFC Tagu a krátkých částí každého měření se vstup nekontroluje; impulz, který celý padne do takové pauzy, také unikne.

**Varování.** Pull-up 56 Ω na svorce, která je zkratovaná na zem nebo ji kontakt či výstup drží v nízké úrovni, odebírá z napájení Bridge Module přes spínač modulu zhruba 59 mA, dokud to trvá. Používejte 56 Ω jen tam, kde je potřeba silný pull-up a vedení není dlouho drženo nízko; jinak zvolte 4,7 kΩ.

### CO₂ a VOC {#air}

Panely CO₂ a VOC se objeví, když je připojený TOWER CO2 Module nebo VOC-LP Tag.

- **CO₂** v ppm. První hodnota přijde asi minutu po spuštění, zatímco modul nabíjí kondenzátor; potom se měří při každém měření, nejvýše každých 16 sekund. Hodnota je filtrovaná od šumu a korigovaná na tlak vzduchu podle barometru, pokud je připojený. Senzor si každých 8 dní sám opraví základní linii, proto místnost občas vyvětrejte; po novém startu se hodnoty ustálí během několika dní.
- **VOC** (těkavé organické látky celkem) v ppb, měří se každých 30 sekund. První hodnoty přijdou asi po pěti minutách zahřívání. S vlhkoměrem na stejném kanálu se hodnota koriguje na vlhkost.

Oba senzory si naučené hodnoty pamatují i po restartu aplikace.

### GPS {#gps}

![Karta GPS](images/cs/gps.webp)

Karta GPS se objeví, když je připojený TOWER GPS Module. Ukazuje, zda má přijímač určenou polohu a kolik družic používá; s určenou polohou také souřadnice, jejich přesnost, nadmořskou výšku a čas z družic. Mapa vedle funguje i bez internetu: státy, řeky, jezera a města, poloha je červená tečka. Tažením se po ní posunete, přiblížíte ji tlačítky + a −, klávesou Ctrl/⌘ s kolečkem myši nebo sevřením prstů; po posunutí mapy přibude třetí tlačítko, které vrátí polohu doprostřed. Ulice ukáže **Zobrazit na mapě**, které otevře polohu v OpenStreetMap. První určení polohy může trvat několik minut a potřebuje výhled na oblohu; se získanou polohou se na modulu rozsvítí zelená LED.

### TOWER NFC Tag {#nfc}

TOWER NFC Tag uchovává webovou adresu. Telefon, který se ho dotkne, ji otevře, například stránku o místnosti nebo zařízení. Karta se objeví, když je tag připojený, a ukazuje adresu na tagu. Napište novou a stiskněte **Zapsat**; bez `https://` se doplní sama. Vejdou se adresy do 240 znaků.

### TOWER Bridge Module {#bridge}

Ukazuje moduly nalezené na jednotlivých kanálech I²C (včetně Relay Module). **Identifikovat** blikne LED na Bridge Module. **Hledat znovu** znovu vyhledá moduly. Když je připojen více než jeden Bridge Module, karta na to upozorní: aplikace čte jen jeden z nich, ten, jehož LED blikne po **Identifikovat**. Ostatní odpojte, jinak se mohou smíchat hodnoty z různých sestav. Karta je na nástěnce vždy poslední.

## Data {#data}

Ukazuje uložené hodnoty za stejná období jako nástěnka, 1 hodinu až 365 dní, nebo za vlastní období jako tabulku, nejnovější nahoře. Každý řádek je průměr za úsek, který roste s délkou období; jak je dlouhý, říká řádek pod tabulkou. **Exportovat CSV** a **Exportovat XLSX** uloží každou jednotlivou hodnotu zvoleného období; soubory XLSX používají váš formát data a času. Exporty mají jeden řádek pro každé měření a kanál I²C. Grafy jsou na Nástěnce. Další senzor na kanálu (Humidity Tag vedle Climate Module) má vlastní řádky; poslední dva sloupce uvádějí senzor a modul.

![Data](images/cs/data.webp)

## Upozornění {#alerts}

Pro každou veličinu nastavte dolní limit (**Pod**) a horní limit (**Nad**). Když hodnota opustí rozsah, dostanete oznámení. Limity platí na obou kanálech; když se veličina měří na obou, oznámení uvádí modul. Platí i pro každý další senzor na kanálu a jeho oznámení uvádí jeho modul.

![Limity upozornění](images/cs/alerts.webp)

- **Hystereze:** o kolik se hodnota musí vrátit dovnitř limitu, než upozornění skončí, aby hodnota blízko limitu nespouštěla upozornění znovu a znovu.
- **Opakovat po:** nejkratší doba mezi dvěma oznámeními pro stejný limit. Když hodnota opustí rozsah znovu dřív, oznámení přijde po uplynutí této doby, pokud je stále mimo rozsah.
- **Oznámit návrat do normy:** oznámí i to, že je hodnota opět v rozsahu.
- **Odpojení zařízení:** oznámí, když minutu nepřijde žádné měření.

![Jak funguje hystereze](diagrams/hysteresis.svg)

V diagramu hodnota stoupne nad limit: upozornění začne a přijde oznámení (červený zvonek). Pokles do pásma hystereze ho neukončí. Upozornění skončí, až když hodnota klesne pod pásmo; je-li zapnuté **Oznámit návrat do normy**, přijde oznámení (zelený zvonek).

Tlačítko **Odeslat** u položky Zkušební oznámení ověří, že oznámení dorazí. Na macOS si TOWER Bridge při prvním spuštění vyžádá povolení k oznámením; jsou-li vypnutá, tlačítko **Odeslat** na to upozorní a **Otevřít nastavení** otevře místo, kde je zapnete. Nedávná upozornění jsou vypsána dole.

## Nastavení {#settings}

- **Obecné:** vzhled (podle systému, světlý, tmavý), jazyk, formát data, formát času, desetinný oddělovač (tečka nebo čárka; volba „Automaticky“ se řídí jazykem), jednotka teploty, hodnota vedle ikony v řádku nabídek nebo oznamovací oblasti a spouštění po přihlášení.
- **Měření:** tlak na hladině moře pro odhad nadmořské výšky a kanály I²C, na kterých se hledají senzory (volba „Automaticky“ používá oba). **Climate Module R1, nebo tagy** určuje pro každý kanál, jak se jmenují čipy Climate Module R1: Humidity, Temperature, Lux Meter a Barometer Tag dohromady vypadají přesně jako on. Volba „Automaticky“ považuje všechny čtyři pohromadě za Climate Module R1.
- **Data:** jak dlouho se hodnoty uchovávají a kde je složka s daty.
- **O aplikaci:** verze a zda vyšla novější ([Aktualizace](#updates)).

### MQTT {#mqtt}

![Jak se připojí další software](diagrams/integrations.svg)

MQTT je ve výchozím stavu vypnuté. Po zapnutí aplikace publikuje každou hodnotu do vašeho vlastního brokeru MQTT, například Mosquitto nebo brokeru v Home Assistant; sama broker neprovozuje. Zadejte **Adresa brokeru** a podle potřeby port, TLS a přihlášení. Změny platí hned a aplikace se k brokeru sama znovu připojí, když vypadne. Stav pod přepínačem říká, zda je připojena.

Každá hodnota se publikuje jako retained zpráva pod předponou témat (výchozí `tower`) s kanálem I²C na konci: `tower/temperature/0`, `tower/humidity/0`, `tower/illuminance/0`, `tower/pressure/0` a `tower/altitude/0`. Senzory na kanálu 1 publikují na `tower/temperature/1` a tak dále. TOWER CO2 Module publikuje na `tower/co2/0` (ppm), VOC-LP Tag na `tower/voc/0` (ppb) a TOWER GPS Module na `tower/gps/0/latitude`, `/longitude`, `/altitude` a `/satellites`. Stav relé se publikuje na `tower/relay/0` (kanál Relay Module) jako `true`, `false`, nebo `null`, dokud není znám. TOWER Sensor Module publikuje na `tower/io/0/vdd` (`true` nebo `false`, jen R1.1), `tower/io/0/a` a `tower/io/0/b` (`off`, `4k7` nebo `56r`) a, dokud je zapnuté **Číst vstup C** a vstup funguje, na `tower/io/0/c` (`true` pro vysokou, `false` pro nízkou úroveň); číslo je kanál I²C modulu. `tower/status` říká `online`, dokud aplikace publikuje, a `offline`, když přestane. Každý senzor publikuje i o úroveň níž, pojmenovaný podle čipu a adresy, například `tower/humidity/0/sht20-40` pro Humidity Tag vedle Climate Module; `tower/humidity/0` dál nese hodnotu Climate Module.

Se zapnutým **Povolit ovládání relé a výstupů** přijímá relé `true` nebo `false` na `tower/relay/0/set` a impulz na `tower/relay/0/pulse`, a Sensor Module přijímá `true` nebo `false` na `tower/io/0/vdd/set` a `off`, `4k7` nebo `56r` na `tower/io/0/a/set` a `tower/io/0/b/set`.

### API a MCP {#api}

Volitelný místní server nabízí REST API, metriky pro Prometheus a server MCP pro AI asistenty; ve výchozím stavu je vypnutý. Změny, jako jsou limity upozornění, přepínání relé, nastavování výstupů Sensor Module nebo zápis do NFC Tagu, vyžadují **Povolit změny**. Jiné počítače musí posílat přístupový token uvedený v nastavení.

Sensor Module je na adrese `/api/v1/io`: `GET` čte jeho stav a `PUT` nastavuje `vdd`, `a` a `b`. Server MCP ho uvádí v `get_device_status` a výstupy nastavuje nástrojem `set_io`; v metrikách pro Prometheus jsou to `tower_bridge_io_vdd`, `tower_bridge_io_pull_up` a `tower_bridge_io_input`.

### Aktualizace {#updates}

Jednou denně se TOWER Bridge zeptá GitHubu na nejnovější verzi; nic dalšího se neodesílá. Když vyjde novější verze, nabídka v řádku nabídek nebo v oznamovací oblasti začíná položkou **Dostupná aktualizace**, nástěnka ukáže pruh s oznámením a jednou přijde upozornění. **Stáhnout** otevře stránku verze se soubory a přehledem změn. Aplikace se sama neaktualizuje.

Novou verzi nainstalujete tak, že TOWER Bridge ukončíte z jeho nabídky a potom:

- **macOS:** otevřete nový soubor DMG a přetáhněte TOWER Bridge do složky Aplikace, kde nahradí starou verzi.
- **Windows:** smažte starý soubor EXE a spusťte nový. V přenosném režimu dejte nový EXE vedle složky `data`.
- **Linux:** smažte starý soubor AppImage, novému nastavte právo ke spuštění a spusťte ho.

Když starý soubor smažete před prvním spuštěním nového, přejde na nový i **Spouštět po přihlášení**. Nastavení a historie zůstanou zachovány.

Sekce O aplikaci na konci nastavení ukazuje verzi, výsledek poslední kontroly a tlačítko **Zkontrolovat nyní**. Denní kontrolu zastavíte vypnutím **Kontrolovat aktualizace**; **Zkontrolovat nyní** funguje i potom.

## Příkazová řádka {#cli}

`tower-bridge-cli` je varianta této aplikace bez okna, pro terminál nebo počítač bez grafického prostředí, třeba Raspberry Pi vedle Bridge Module. Sdílí s touto aplikací nastavení i historii:

- samotné `tower-bridge-cli` otevře nástěnku v terminálu: hodnoty s grafy, relé, GPS, NFC, vstupy a výstupy, dokud je připojený Sensor Module, upozornění a protokol;
- `status`, `watch`, `relay`, `io`, `gps`, `nfc` a `export` vypíšou totéž co aplikace, jako text nebo jako JSON pro skripty;
- `tower-bridge-cli run` dělá totéž co tato aplikace, jen bez okna: ukládá historii, hlídá limity upozornění, publikuje do MQTT a nabízí [API](#api).

`tower-bridge-cli io` ukáže stav Sensor Module. `io vdd true` a `io vdd false` přepínají VDD; `io a` a `io b` přijímají `off`, `4k7` nebo `56r` a vybírají pull-up.

Běží vždy jen jedno z nich, protože Bridge Module může používat jen jeden program. Když běží tato aplikace, příkazy jdou přes její API server, proto ho zapněte v části [API a MCP](#api); přepínání relé a výstupů z příkazové řádky vyžaduje **Povolit změny**; `watch` a nástěnka se aplikace ptají jen jednou za sekundu, takže jim krátký impulz na vstupu C může uniknout. Úplný popis je v souboru docs/cli.md ve zdrojovém kódu.

## Řešení potíží {#troubleshooting}

- **Zařízení není připojeno:** zkontrolujte kabel USB. Zařízení může současně používat jen jeden program, ukončete proto jiné nástroje, které ho mohou držet.
- **Už běží jiný TOWER Bridge:** Bridge Module a data této aplikace drží `tower-bridge-cli run` nebo jeho nástěnka. Ukončete ho a spusťte aplikaci znovu.
- **Chybí oprávnění (Linux):** nainstalujte [pravidlo udev](#install) a zařízení znovu připojte.
- **Senzory nenalezeny:** zkontrolujte, že jsou moduly a tagy dobře zasunuté, a stiskněte **Hledat znovu**. Kanály I²C nechte na „Automaticky“, nebo nastavte kanál, ke kterému jsou připojeny.
- **Dvě zařízení na jedné adrese I²C:** Lux Meter Tag nebo Barometer Tag na stejném kanálu jako Climate Module používá stejnou adresu jako senzor modulu a oba dávají poškozené hodnoty. Přesuňte tag na druhý kanál. Humidity Tag a Temperature Tag mohou zůstat vedle Climate Module R2.
- **Stav relé je neznámý:** přepněte relé jednou pomocí Aktivovat TRUE nebo Aktivovat FALSE.
- **Vstup C neukazuje úroveň (Linux):** poznámka pod **Číst vstup C** říká „Vstup C potřebuje přímý přístup k Bridge Module přes USB HID (na Linuxu bez ovladače hid_ft260).“ Ovladač jádra hid_ft260 drží Bridge Module a aplikace přes něj vstup číst nemůže. Ovladač nyní odeberte z jádra příkazem `sudo modprobe -r hid_ft260` a zakažte jeho načítání, aby se znovu nenačetl (postup je v docs/linux.md ve zdrojovém kódu), potom Bridge Module znovu připojte; výstupy mezitím fungují.
- **Oznámení nechodí:** povolte oznámení pro TOWER Bridge v nastavení systému a použijte **Odeslat** u položky Zkušební oznámení.

## O aplikaci {#about}

TOWER Bridge je otevřený software pod licencí MIT, © HARDWARIO a.s. Dokumentace platformy TOWER je na [docs.hardwario.com/tower](https://docs.hardwario.com/tower/); hardware koupíte v [online obchodě HARDWARIO](https://www.hardwario.store/).

TOWER Bridge obsahuje software, písma, ikony a mapová data jiných autorů; jejich licence najdete v části [Licence třetích stran](#notices).
