# Návod k aplikaci TOWER Bridge

TOWER Bridge zobrazuje hodnoty z modulu HARDWARIO TOWER Climate Module a senzorových tagů TOWER připojených přes TOWER Bridge Module, ukládá jejich historii a ovládá TOWER Relay Module. Návod popisuje verzi {version}.

## Úvod {#introduction}

Potřebujete:

- **TOWER Bridge Module** připojený k počítači přes USB.
- **TOWER Climate Module** (revize R1 nebo R2) pro teplotu, relativní vlhkost, osvětlení a atmosférický tlak.
- Volitelně senzorové tagy TOWER, samostatně nebo vedle Climate Module:
  - **TOWER Humidity Tag** (s čipem HTS221, HDC2080, SHT20 nebo SHT30, který aplikace ukazuje za jeho názvem)
  - **TOWER Temperature Tag**
  - **TOWER Lux Meter Tag**
  - **TOWER Barometer Tag**
- Volitelně **TOWER Relay Module**, bistabilní relé, které ovládáte z aplikace.
- Volitelně **TOWER NFC Tag**, který telefonu, jenž se ho dotkne, předá webovou adresu podle vaší volby.
- Volitelně **TOWER CO2 Module** (oxid uhličitý), **TOWER VOC-LP Tag** nebo **TOWER VOC Tag** (těkavé organické látky) a **TOWER GPS Module** (poloha).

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

Ikona ukazuje aktuální hodnotu veličiny zvolené v nastavení. Její nabídka otevírá nástěnku, vypisuje všechny hodnoty a stav připojení, zapíná a vypíná **Spouštět po přihlášení** a MQTT a ukončuje aplikaci. Zavřením okna nástěnky aplikace běží dál. Když veličinu měří více senzorů, na obou kanálech nebo vedle sebe na jednom, například Climate Module a Humidity Tag, má každý vlastní řádek, kanál 0 jako první: řádek prvního senzoru říká jen *Teplota*, ostatní přidávají svůj modul, například *Teplota (Humidity Tag)*. Když vyjde novější verze TOWER Bridge, nabídka začíná položkou **Dostupná aktualizace**, která otevře její stránku ke stažení ([Aktualizace](#updates)).

## Nástěnka {#dashboard}

Nástěnka ukazuje Relay Module, poslední hodnotu každé veličiny s grafem, karty TOWER NFC Tag a TOWER GPS Module, pokud jsou připojené, a TOWER Bridge Module. **Sbalit** dole v postranním panelu ho sbalí na ikony; šipka na stejném místě ho zase rozbalí. Panel nebo čáru má jen to, co je právě připojené; hodnoty modulu, který byl mezitím odpojen, zůstávají na stránce Data. **Poslední aktualizace** nahoře říká, kdy proběhlo poslední měření. Vedle ní **Interval** určuje, jak často se senzory měří, od 5 sekund do 3 minut (ve výchozím stavu 20 sekund).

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

Když se stejná veličina měří na obou kanálech, například teplotu měří Climate Module i Humidity Tag, panel ukazuje obě hodnoty, pro každý kanál čáru ve vlastní barvě a pod grafem pro každý z nich řádek s min, průměrem a max. Barevná tečka na začátku řádku vybírá barvu jeho čáry a záhlaví sloupců zapínají a vypínají čáry min, průměru a max. Kliknutím na název řádku, například *Humidity Tag*, jeho čáru v grafu skryjete; řádek zešedne a další kliknutí čáru vrátí. Jedna čára zůstává vždy. Stejně je to s více senzory jedné veličiny na jednom kanálu, například s Humidity Tag nebo Temperature Tag vedle Climate Module: každý má vlastní čáru v barvě, kterou nepoužívá žádný kanál. Skrytá čára takového senzoru se vrátí po zavření okna.

![Panel se dvěma zdroji](images/cs/chart.webp)

### Relay Module {#relay}

![Panel Relay Module](images/cs/relay.webp)

Relé je bistabilní, takže si polohu drží i bez napájení. Jeho stav je **TRUE** (zelená LED na modulu) nebo **FALSE** (červená LED). Po výpadku napájení aplikace polohu nezná; stav je **Neznámý**, dokud relé jednou nepřepnete.

![Stavy relé](diagrams/relay-states.svg)

- **Aktivovat TRUE** a **Aktivovat FALSE** relé přepnou.
- **Impulz TRUE** a **Impulz FALSE** přepnou do daného stavu na dobu nastavenou v poli **Délka impulzu** (0,5 s až 1 hodina, výchozí 2 s) a pak zpět. Tlačítko se během impulzu vyplňuje. Dalším kliknutím impulz předčasně ukončíte.

![Impulz do stavu TRUE](diagrams/relay-pulse.svg)

### CO₂, eCO₂ a VOC {#air}

Panely CO₂ a VOC se objeví, když je připojený TOWER CO2 Module, VOC-LP Tag nebo VOC Tag.

- **CO₂** v ppm. První hodnota přijde asi minutu po spuštění, zatímco modul nabíjí kondenzátor; potom se měří při každém měření, nejvýše každých 16 sekund. Hodnota je filtrovaná od šumu a korigovaná na tlak vzduchu podle barometru, pokud je připojený. Senzor si každých 8 dní sám opraví základní linii, proto místnost občas vyvětrejte; po novém startu se hodnoty ustálí během několika dní.
- **VOC** (těkavé organické látky celkem) v ppb. VOC-LP Tag měří každých 30 sekund a první hodnoty dá asi po pěti minutách zahřívání; VOC Tag měří každou sekundu a první hodnotu dá asi po 15 sekundách. S vlhkoměrem na stejném kanálu se hodnota koriguje na vlhkost.
- **eCO₂** v ppm, jen z VOC Tagu: odhad CO₂ z těkavých látek, ne měření CO₂.

Oba senzory si naučené hodnoty pamatují i po restartu aplikace.

### GPS {#gps}

![Karta GPS](images/cs/gps.webp)

Karta GPS se objeví, když je připojený TOWER GPS Module. Ukazuje, zda má přijímač určenou polohu a kolik družic používá; s určenou polohou také souřadnice, jejich přesnost, nadmořskou výšku a čas z družic. Mapa vedle funguje i bez internetu: státy, řeky, jezera a města, poloha je červená tečka. Tažením se po ní posunete, přiblížíte ji tlačítky + a −, klávesou Ctrl/⌘ s kolečkem myši nebo sevřením prstů; po posunutí mapy přibude třetí tlačítko, které vrátí polohu doprostřed. Ulice ukáže **Zobrazit na mapě**, které otevře polohu v OpenStreetMap. První určení polohy může trvat několik minut a potřebuje výhled na oblohu; se získanou polohou se na modulu rozsvítí zelená LED.

### TOWER NFC Tag {#nfc}

TOWER NFC Tag uchovává webovou adresu. Telefon, který se ho dotkne, ji otevře, například stránku o místnosti nebo zařízení. Karta se objeví, když je tag připojený, a ukazuje adresu na tagu. Napište novou a stiskněte **Zapsat**; bez `https://` se doplní sama. Vejdou se adresy do 240 znaků. Tag bez formátu NDEF se naformátuje při prvním zápisu; karta na to upozorní. Pro [nástěnku v telefonu](#phone) stiskněte **Zapsat odkaz na nástěnku**: tag dostane odkaz s tokenem jen pro čtení a telefony ve stejné síti z něj otevřou nástěnku. Do pole před tlačítkem patří adresa, na které telefony tento počítač najdou; když ho necháte prázdné, použije se adresa uvedená pod ním. V **Nástěnka v telefonu ukazuje** zvolte **Všechny hodnoty**, nebo **Jen vybrané** a zaškrtněte měřené hodnoty, které má nástěnka ukázat. **Použít token** dá do odkazu token jen pro čtení; pro odkaz bez něj zapněte **Nástěnka bez tokenu** v Nastavení, API a MCP. Tlačítko funguje, jen když jsou zapnuté **Zapnout API server** a **Povolit přístup ze sítě**. Když aplikace sleduje vzdálený bridge, odkaz vede na nástěnku toho počítače, s jeho adresou a tokenem jen pro čtení; vzdálený bridge k tomu potřebuje **Povolit změny**.

### TOWER Bridge Module {#bridge}

Ukazuje moduly nalezené na jednotlivých kanálech I²C (včetně Relay Module). TOWER LCD Module a TOWER Sensor Module jsou v seznamu s poznámkou **není podporován**: aplikace je najde, ale nepoužívá. **Identifikovat** blikne LED na Bridge Module. **Hledat znovu** znovu vyhledá moduly. Když je připojen více než jeden Bridge Module, karta na to upozorní: aplikace čte jen jeden z nich, ten, jehož LED blikne po **Identifikovat**. Ostatní odpojte, jinak se mohou smíchat hodnoty z různých sestav. Karta je na nástěnce vždy poslední.

## Data {#data}

Ukazuje uložené hodnoty za stejná období jako nástěnka, 1 hodinu až 365 dní, nebo za vlastní období jako tabulku, nejnovější nahoře. Každý řádek je průměr za úsek, který roste s délkou období; jak je dlouhý, říká řádek pod tabulkou. **Exportovat CSV** a **Exportovat XLSX** uloží každou jednotlivou hodnotu zvoleného období; soubory XLSX používají váš formát data a času. Soubory XLSX uvádějí každý čas dvakrát, místní a v UTC (sloupec **Čas (UTC)**), takže hodinu, která se na konci letního času opakuje, lze rozlišit; v CSV nese sloupec `timestamp` posun od UTC. Exporty mají jeden řádek pro každé měření a kanál I²C a jeden pro každé měření dalšího senzoru na kanálu (Humidity Tag vedle Climate Module), který jmenuje poslední sloupec. Grafy jsou na Nástěnce. Když aplikace sleduje [vzdálený bridge](#remote-bridge), tabulka, grafy, poslední upozornění i oba exporty pocházejí z druhého počítače; soubory CSV se uloží tak, jak je zapíše on, s teplotou v jednotce nastavené tam.

![Data](images/cs/data.webp)

## Upozornění {#alerts}

Pro každou veličinu nastavte dolní limit (**Pod**) a horní limit (**Nad**). Když hodnota opustí rozsah, dostanete oznámení. Limity platí na obou kanálech; když se veličina měří na obou, oznámení uvádí modul.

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
- **Bridge:** bridge na jiných počítačích, které aplikace může sledovat, každý s vlastním názvem ([Vzdálený bridge](#remote-bridge)). Bridge Module připojený k tomuto počítači žádné nastavení nepotřebuje.
- **Měření:** tlak na hladině moře pro odhad nadmořské výšky a kanály I²C, na kterých se hledají senzory (volba „Automaticky“ používá oba).
- **Data:** jak dlouho se hodnoty uchovávají a kde je složka s daty.
- **O aplikaci:** verze a zda vyšla novější ([Aktualizace](#updates)).

### Vzdálený bridge {#remote-bridge}

Bridge Module může být připojený i k jinému počítači, třeba k Raspberry Pi, na kterém běží `tower-bridge-cli run` ([Příkazová řádka](#cli)). Tam zastavte `run` a zapněte jeho API server s přístupem ze sítě a se změnami: `tower-bridge-cli config set api.enabled true` a totéž s `api.allow_lan` a `api.allow_control`. Změny dovolí této aplikaci přepínat relé, zapisovat NFC Tag a měnit limity upozornění. Přístupový token vypíše `tower-bridge-cli config get api.token`. Pak `run` znovu spusťte.

V této aplikaci otevřete Nastavení, v části Bridge klikněte na **Přidat bridge** a vyplňte pole **Název** (například Kancelář), **Adresa** (například `raspberrypi.local`, s `:port`, pokud to není 8180) a **Přístupový token**. Přidaný bridge se sám nevybere: vyberte ho v nabídce nahoře v postranním panelu, kde **Tento počítač** znamená Bridge Module připojený k tomuto počítači. **Nalezeno v síti** v části Bridge ukazuje počítače, jejichž API server se v síti ohlašuje (viz [API a MCP](#api)); výběr jednoho ho přidá jako nový bridge s jeho IP adresou a portem, zadejte proto jeho přístupový token. Jeho IP adresa se může změnit, když router přidělí novou; název jako raspberrypi.local platí dál. Nástěnka, relé, GPS, NFC a upozornění pak fungují stejně jako s Bridge Module u tohoto počítače a aplikace se po výpadku spojení sama znovu připojí. Historii ukládá, limity upozornění hlídá a do MQTT publikuje ten druhý počítač: limity změněné tady se uloží tam, interval měření se nastavuje tam a části Měření, MQTT a API a MCP jsou tady skryté.

Pro každý počítač přidejte jeden bridge, třeba Kancelář a Sklad. Aplikace sleduje jen vybraný bridge; jeho název je na začátku oznámení, v nabídce v řádku nabídek nebo v oznamovací oblasti a pod nadpisem stránky Upozornění. Název nesmí být prázdný ani stejný jako u jiného bridge. **Odebrat** bridge hned a bez dotazu smaže ze seznamu; pokud byl vybraný, aplikace se vrátí k tomuto počítači. Výběr zůstane i po restartu aplikace.

Pro šifrované spojení tam před spuštěním `run` zadejte ještě `tower-bridge-cli config set api.tls true`; jeho log a `tower-bridge-cli status` pak ukážou otisk certifikátu (SHA-256). Tady zapněte **Šifrované spojení (HTTPS)** a ten otisk vložte do pole **Otisk certifikátu**. Aplikace se připojí jen ke vzdálenému bridge, jehož certifikát mu odpovídá, a jinému nepošle nic, ani token. Když se certifikát později změní (protože ho tam někdo smazal a vytvořil znovu), Nástěnka hlásí, že se neshoduje, dokud nevložíte nový otisk; pokud ho nikdo nevyměnil, může spojení někdo odposlouchávat.

Bez HTTPS jdou token i data po síti nešifrovaně, proto vzdálený bridge používejte jen v síti, které důvěřujete. Spojení zašifruje i VPN jako Tailscale nebo WireGuard a dosáhne na vzdálený bridge i mimo místní síť; adresou je pak jeho adresa ve VPN. Dokud aplikace sleduje vzdálený bridge, neběží v ní API server, takže příkazy `tower-bridge-cli` na tomto počítači skončí s návratovým kódem 3.

### MQTT {#mqtt}

![Jak se připojí další software](diagrams/integrations.svg)

MQTT je ve výchozím stavu vypnuté. Po zapnutí aplikace publikuje každou hodnotu do vašeho vlastního brokeru MQTT, například Mosquitto nebo brokeru v Home Assistant; sama broker neprovozuje. Zadejte **Adresa brokeru** a podle potřeby port, TLS a přihlášení. Změny platí hned a aplikace se k brokeru sama znovu připojí, když vypadne. Stav pod přepínačem říká, zda je připojena.

Každá hodnota se publikuje jako retained zpráva pod předponou témat (výchozí `tower`) s kanálem I²C na konci: `tower/temperature/0`, `tower/humidity/0`, `tower/illuminance/0`, `tower/pressure/0` a `tower/altitude/0`. Senzory na kanálu 1 publikují na `tower/temperature/1` a tak dále. TOWER CO2 Module publikuje na `tower/co2/0` (ppm), VOC-LP Tag nebo VOC Tag na `tower/voc/0` (ppb), VOC Tag také na `tower/eco2/0` (ppm) a TOWER GPS Module na `tower/gps/0/latitude`, `/longitude`, `/altitude` a `/satellites`. Stav relé se publikuje na `tower/relay/0` (kanál Relay Module) jako `true`, `false`, nebo `null`, dokud není znám. `tower/status` říká `online`, dokud aplikace publikuje, a `offline`, když přestane. Další senzor veličiny na kanálu, například Humidity Tag vedle Climate Module, publikuje o úroveň níž s číslem od 1: `tower/humidity/0/1`. `tower/humidity/0` zůstává hodnotou Climate Module. Čísla jdou podle pořadí čipů a jejich adres, takže se posunou, když přibude nebo zmizí senzor, který je v tom pořadí dřív.

Se zapnutým **Povolit ovládání relé** přijímá relé `true` nebo `false` na `tower/relay/0/set` a impulz na `tower/relay/0/pulse`.

### API a MCP {#api}

Volitelný místní server nabízí REST API, metriky pro Prometheus a server MCP pro AI asistenty; ve výchozím stavu je vypnutý. Změny, jako jsou limity upozornění, přepínání relé nebo zápis do NFC Tagu, vyžadují **Povolit změny**. Jiné počítače musí posílat přístupový token uvedený v nastavení. **Token jen pro čtení** smí jen číst živé hodnoty, historii a upozornění; **Nový** ho nahradí a starému ukončí přístup. Se zapnutým **HTTPS** se navíc musí připojit přes HTTPS; nastavení ukazuje otisk certifikátu (SHA-256), který vložte v Nastavení, Bridge na počítači, který se sem připojuje. Certifikát je ve složce s daty jako `api-cert.pem` a `api-key.pem`; pro nový oba smažte a API server vypněte a znovu zapněte. Když je zapnuté **Povolit přístup ze sítě** a **Ohlašovat v síti** (ve výchozím stavu zapnuté), najdou ostatní počítače tento server v nastavení Bridge pod **Nalezeno v síti**.

### Nástěnka v telefonu {#phone}

Telefon ve stejné síti může ukázat živé hodnoty a grafy ve webovém prohlížeči, bez aplikace. V nastavení zapněte **Zapnout API server** a **Povolit přístup ze sítě** a v telefonu otevřete `http://<adresa tohoto počítače>:8180/#t=<token>`, kde za `#t=` je **Token jen pro čtení** z nastavení. S `?metrics=temperature,humidity` za `/` ukáže stránka jen tyto hodnoty. Stránka jen čte: ukazuje hodnoty, grafy za zvolený rozsah a aktivní upozornění, v jazyce a ve světlém nebo tmavém režimu telefonu. Otevřená může být nejvýše na 6 stránkách najednou, z jednoho telefonu nejvýše na 2. Kdokoli, kdo se tagu dotkne nebo odkaz uvidí, může v té síti hodnoty číst. Odkaz s vybranými hodnotami jen určuje, co stránka ukáže: jeho token může číst i ostatní. **Nový** u tokenu jen pro čtení ukončí všechny odkazy se starým tokenem, proto pak odkaz na nástěnku zapište na tag znovu. Se zapnutou volbou **Nástěnka bez tokenu** otevře stránku bez tokenu kdokoli v této síti a karta NFC umí zapsat odkaz bez něj. Bez tokenu se nástěnka otevře jen přes IP adresu, jméno `.local` nebo název počítače bez domény. Taková stránka jen čte, jako token jen pro čtení; zbytek API, `/metrics` a MCP token dál potřebují. Není co obnovovat ani odvolávat: vypnutím volby stránku pro telefony bez tokenu zavřete. Se zapnutým **HTTPS** začíná odkaz `https://` a prohlížeč telefonu varuje, že spojení není soukromé, protože si certifikát vytvořil tento počítač sám. Otevřete podrobnosti certifikátu a porovnejte začátek a konec jeho otisku SHA-256, třeba první a poslední čtyři dvojice znaků, s otiskem v nastavení v části API a MCP. Pokračujte, jen když se shodují. Bez HTTPS je spojení nešifrované HTTP, proto ho používejte jen v síti, které důvěřujete. Stránka po otevření token z adresy odstraní, takže záložka nebo ikona na ploše vytvořená z otevřené stránky nefunguje: otevřete znovu původní odkaz. Tento odkaz může nést NFC Tag, viz [TOWER NFC Tag](#nfc). Telefony otevírají adresu zapsanou na tagu, proto dejte tomuto počítači pevnou adresu nebo mu ji rezervujte v nastavení DHCP v routeru. Názvy končící na `.local` v Androidu spolehlivě nefungují.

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

- samotné `tower-bridge-cli` otevře nástěnku v terminálu: hodnoty s grafy, relé, GPS, NFC, upozornění a protokol;
- `status`, `watch`, `relay`, `gps`, `nfc` a `export` vypíšou totéž co aplikace, jako text nebo jako JSON pro skripty;
- `tower-bridge-cli run` dělá totéž co tato aplikace, jen bez okna: ukládá historii, hlídá limity upozornění, publikuje do MQTT a nabízí [API](#api).

Běží vždy jen jedno z nich, protože Bridge Module může používat jen jeden program. Když běží tato aplikace, příkazy jdou přes její API server, proto ho zapněte v části [API a MCP](#api); přepínání relé z příkazové řádky vyžaduje **Povolit změny**. Úplný popis je v souboru docs/cli.md ve zdrojovém kódu.

## Řešení potíží {#troubleshooting}

- **Zařízení není připojeno:** zkontrolujte kabel USB. Zařízení může současně používat jen jeden program, ukončete proto jiné nástroje, které ho mohou držet.
- **Už běží jiný TOWER Bridge:** Bridge Module a data této aplikace drží `tower-bridge-cli run` nebo jeho nástěnka. Ukončete ho a spusťte aplikaci znovu.
- **Vzdálený bridge není dostupný:** zkontrolujte pole **Adresa**, zda je druhý počítač zapnutý a zda na něm běží `tower-bridge-cli run` se zapnutými `api.enabled` a `api.allow_lan` ([Vzdálený bridge](#remote-bridge)).
- **Vzdálený bridge odmítl token:** na druhém počítači ho znovu vypište příkazem `tower-bridge-cli config get api.token` a vložte do pole **Přístupový token**.
- **Vzdálený bridge nepovoluje změny:** zastavte tam `run`, spusťte `tower-bridge-cli config set api.allow_control true` a `run` znovu spusťte.
- **Chybí oprávnění (Linux):** nainstalujte [pravidlo udev](#install) a zařízení znovu připojte.
- **Senzory nenalezeny:** zkontrolujte, že jsou moduly a tagy dobře zasunuté, a stiskněte **Hledat znovu**. Kanály I²C nechte na „Automaticky“, nebo nastavte kanál, ke kterému jsou připojeny.
- **Dvě zařízení na jedné adrese I²C:** Lux Meter Tag nebo Barometer Tag na stejném kanálu jako Climate Module používá adresu senzoru modulu a oba dávají špatné hodnoty. Připojte tag na druhý kanál. Humidity Tag a Temperature Tag mohou zůstat vedle Climate Module R2. Do minuty od připojení (u tagu přidaného za běhu do 10 minut) aplikace upozorní bannerem **Dvě zařízení na jedné adrese I²C**, který uvede senzor a kanál, na který tag přesunout.
- **Stav relé je neznámý:** přepněte relé jednou pomocí Aktivovat TRUE nebo Aktivovat FALSE.
- **Oznámení nechodí:** povolte oznámení pro TOWER Bridge v nastavení systému a použijte **Odeslat** u položky Zkušební oznámení.

## O aplikaci {#about}

TOWER Bridge je otevřený software pod licencí MIT, © HARDWARIO a.s. Dokumentace platformy TOWER je na [docs.hardwario.com/tower](https://docs.hardwario.com/tower/); hardware koupíte v [online obchodě HARDWARIO](https://www.hardwario.store/).

TOWER Bridge obsahuje software, písma, ikony a mapová data jiných autorů; jejich licence najdete v části [Licence třetích stran](#notices).
