# Návod k aplikácii TOWER Bridge

TOWER Bridge zobrazuje hodnoty z modulu HARDWARIO TOWER Climate Module a senzorových tagov TOWER pripojených cez TOWER Bridge Module, ukladá ich históriu a ovláda TOWER Relay Module. Návod opisuje verziu {version}.

## Úvod {#introduction}

Potrebujete:

- **TOWER Bridge Module** pripojený k počítaču cez USB.
- **TOWER Climate Module** (revízia R1 alebo R2) pre teplotu, relatívnu vlhkosť, osvetlenie a atmosférický tlak.
- Voliteľne senzorové tagy TOWER, samostatne alebo vedľa Climate Module:
  - **TOWER Humidity Tag** (s čipom HTS221, HDC2080, SHT20 alebo SHT30, ktorý aplikácia ukazuje za jeho názvom)
  - **TOWER Temperature Tag**
  - **TOWER Lux Meter Tag**
  - **TOWER Barometer Tag**
- Voliteľne **TOWER Relay Module**, bistabilné relé, ktoré ovládate z aplikácie.
- Voliteľne **TOWER NFC Tag**, ktorý odovzdá zvolenú webovú adresu telefónu, ktorý sa ho dotkne.
- Voliteľne **TOWER CO2 Module** (oxid uhličitý), **TOWER VOC-LP Tag** alebo **TOWER VOC Tag** (prchavé organické látky) a **TOWER GPS Module** (poloha).

Aplikácia beží v lište ponúk (macOS) alebo v oblasti oznámení (Windows, Linux). Meria aj so zatvoreným oknom.

## Prvé kroky {#getting-started}

### Inštalácia {#install}

- **macOS:** otvorte súbor DMG a presuňte TOWER Bridge do priečinka Aplikácie.
- **Windows:** spustite súbor EXE. Inštalácia nie je potrebná; okno používa WebView2, ktorý je súčasťou Windows 11.
- **Linux:** nastavte súboru AppImage právo na spustenie a spustite ho. Nainštalujte pravidlo udev z projektu, aby aplikácia mohla otvoriť zariadenie bez práv správcu.

### Pripojenie hardvéru {#connect}

Zasuňte Climate Module, prípadne aj Relay Module, do Bridge Module a pripojte ho cez USB. Aplikácia moduly nájde za niekoľko sekúnd. Keď moduly vymeníte počas behu aplikácie, stlačte na Nástenke **Hľadať znova**.

![Ako sa hardvér zapája](diagrams/hardware.svg)

Relay Module a tagy sú voliteľné, preto majú prerušovaný obrys.

Bridge Module má dva kanály I²C a senzory môžu byť na oboch, napríklad Climate Module vnútri na kanáli 0 a tagy vonku na kanáli 1. Aplikácia hľadá na oboch kanáloch a tag pripojený počas behu nájde do minúty.

### Lišta ponúk a oblasť oznámení {#tray}

Ikona ukazuje aktuálnu hodnotu veličiny zvolenej v nastaveniach. Jej ponuka otvára nástenku, vypisuje všetky hodnoty a stav pripojenia, zapína a vypína **Spúšťať po prihlásení** a MQTT a ukončuje aplikáciu. Zatvorením okna nástenky aplikácia beží ďalej. Keď veličinu meria viac senzorov, na oboch kanáloch alebo vedľa seba na jednom, napríklad Climate Module a Humidity Tag, má každý vlastný riadok, kanál 0 prvý: riadok prvého senzora hovorí len *Teplota*, ostatné pridávajú svoj modul, napríklad *Teplota (Humidity Tag)*. Keď vyjde novšia verzia TOWER Bridge, ponuka začína položkou **Dostupná aktualizácia**, ktorá otvorí jej stránku na stiahnutie ([Aktualizácie](#updates)).

## Nástenka {#dashboard}

Nástenka ukazuje Relay Module, poslednú hodnotu každej veličiny s grafom, karty TOWER NFC Tag a TOWER GPS Module, ak sú pripojené, a TOWER Bridge Module. **Zbaliť** dole v bočnom paneli ho zbalí na ikony; šípka na tom istom mieste ho znova rozbalí. Panel alebo čiaru má len to, čo je práve pripojené; hodnoty modulu, ktorý bol medzitým odpojený, zostávajú na stránke Dáta. **Posledná aktualizácia** hore hovorí, kedy prebehlo posledné meranie. Vedľa nej **Interval** určuje, ako často sa senzory merajú, od 5 sekúnd do 3 minút (predvolene 20 sekúnd).

![Nástenka](images/sk/dashboard.webp)

### Grafy {#charts}

![Časti panelu s grafom](diagrams/chart-card.svg)

1. **Farba:** vyberá farbu čiary.
2. **Zdroj dát:** prejdite myšou na ikonu ⓘ a uvidíte modul, kanál I²C, adresu a senzor, z ktorého hodnoty pochádzajú.
3. **Obnovenie:** vráti zvolené časové obdobie.
4. **Maximalizácia:** zväčší graf; ďalším stlačením alebo klávesom <kbd>Esc</kbd> ho vrátite.
5. **Presun:** presuňte panel na nové miesto; poradie sa zapamätá.
6. **Graf:** prejdite naň myšou a uvidíte presnú hodnotu a čas.
7. **Min, priemer, max:** pre zobrazený úsek. Kliknutím zobrazíte alebo skryjete ich čiaru v grafe.

Časové obdobie vyberte nad grafmi, od 1 hodiny do 365 dní. Všetky grafy na stránke sa posúvajú spoločne.

| Akcia | Ako na to |
|---|---|
| Posun | Ťahajte graf doľava alebo doprava |
| Priblíženie | <kbd>Ctrl</kbd> + koliesko (na macOS <kbd>⌘</kbd> + koliesko), alebo gesto na touchpade |
| Priblíženie úseku | <kbd>Shift</kbd> + ťahanie |
| Návrat na časové obdobie | Ikona obnovenia (4) |

Červený okraj hore na paneli znamená, že hodnota je mimo limitov upozornenia; v grafe je oblasť za limitom podfarbená svetločerveno.

Keď sa rovnaká veličina meria na oboch kanáloch, napríklad teplotu meria Climate Module aj Humidity Tag, panel ukazuje obe hodnoty, pre každý kanál čiaru vo vlastnej farbe a pod grafom pre každý z nich riadok s min, priemerom a max. Farebná bodka na začiatku riadku vyberá farbu jeho čiary a záhlavia stĺpcov zapínajú a vypínajú čiary min, priemeru a max. Kliknutím na názov riadku, napríklad *Humidity Tag*, jeho čiaru v grafe skryjete; riadok zošedne a ďalšie kliknutie čiaru vráti. Jedna čiara zostáva vždy. Rovnako je to s viacerými senzormi jednej veličiny na jednom kanáli, napríklad s Humidity Tag alebo Temperature Tag vedľa Climate Module: každý má vlastnú čiaru vo farbe, ktorú nepoužíva žiadny kanál. Skrytá čiara takého senzora sa vráti po zatvorení okna.

![Panel s dvoma zdrojmi](images/sk/chart.webp)

### Relay Module {#relay}

![Panel Relay Module](images/sk/relay.webp)

Relé je bistabilné, takže si polohu drží aj bez napájania. Jeho stav je **TRUE** (zelená LED na module) alebo **FALSE** (červená LED). Po výpadku napájania aplikácia polohu nepozná; stav je **Neznámy**, kým relé raz neprepnete.

![Stavy relé](diagrams/relay-states.svg)

- **Aktivovať TRUE** a **Aktivovať FALSE** relé prepnú.
- **Impulz TRUE** a **Impulz FALSE** prepnú do daného stavu na čas nastavený v poli **Dĺžka impulzu** (0,5 s až 1 hodina, predvolene 2 s) a potom späť. Tlačidlo sa počas impulzu vypĺňa. Ďalším kliknutím impulz predčasne ukončíte.

![Impulz do stavu TRUE](diagrams/relay-pulse.svg)

### CO₂, eCO₂ a VOC {#air}

Panely CO₂ a VOC sa objavia, keď je pripojený TOWER CO2 Module, VOC-LP Tag alebo VOC Tag.

- **CO₂** v ppm. Prvá hodnota príde asi minútu po spustení, kým modul nabíja kondenzátor; potom sa meria pri každom meraní, najviac každých 16 sekúnd. Hodnota je filtrovaná od šumu a korigovaná na tlak vzduchu podľa barometra, ak je pripojený. Senzor si každých 8 dní sám opraví základnú líniu, preto miestnosť občas vyvetrajte; po novom štarte sa hodnoty ustália v priebehu niekoľkých dní.
- **VOC** (prchavé organické látky celkom) v ppb. VOC-LP Tag meria každých 30 sekúnd a prvé hodnoty dá asi po piatich minútach zahrievania; VOC Tag meria každú sekundu a prvú hodnotu dá asi po 15 sekundách. S vlhkomerom na rovnakom kanáli sa hodnota koriguje na vlhkosť.
- **eCO₂** v ppm, len z VOC Tagu: odhad CO₂ z prchavých látok, nie meranie CO₂.

Oba senzory si naučené hodnoty pamätajú aj po reštarte aplikácie.

### GPS {#gps}

![Karta GPS](images/sk/gps.webp)

Karta GPS sa objaví, keď je pripojený TOWER GPS Module. Ukazuje, či má prijímač určenú polohu a koľko družíc používa; s určenou polohou aj súradnice, ich presnosť, nadmorskú výšku a čas z družíc. Mapa vedľa funguje aj bez internetu: štáty, rieky, jazerá a mestá, poloha je červená bodka. Ťahaním sa po nej posuniete, priblížite ju tlačidlami + a −, klávesom Ctrl/⌘ s kolieskom myši alebo zovretím prstov; po posunutí mapy pribudne tretie tlačidlo, ktoré vráti polohu doprostred. Ulice ukáže **Zobraziť na mape**, ktoré otvorí polohu v OpenStreetMap. Prvé určenie polohy môže trvať niekoľko minút a potrebuje výhľad na oblohu; so získanou polohou sa na module rozsvieti zelená LED.

### TOWER NFC Tag {#nfc}

TOWER NFC Tag uchováva webovú adresu. Telefón, ktorý sa ho dotkne, ju otvorí, napríklad stránku o miestnosti alebo zariadení. Karta sa objaví, keď je tag pripojený, a ukazuje adresu na tagu. Napíšte novú a stlačte **Zapísať**; bez `https://` sa doplní sama. Zmestia sa adresy do 240 znakov. Tag bez formátu NDEF sa naformátuje pri prvom zápise; karta na to upozorní. Pre [nástenku v telefóne](#phone) stlačte **Zapísať odkaz na nástenku**: tag dostane odkaz s tokenom len na čítanie a telefóny v rovnakej sieti z neho otvoria nástenku. Do poľa pred tlačidlom patrí adresa, na ktorej telefóny tento počítač nájdu; keď ho necháte prázdne, použije sa adresa uvedená pod ním. V **Nástenka v telefóne ukazuje** zvoľte **Všetky hodnoty**, alebo **Len vybrané** a zaškrtnite merané hodnoty, ktoré má nástenka ukázať. **Použiť token** dá do odkazu token len na čítanie; pre odkaz bez neho zapnite **Nástenka bez tokenu** v Nastaveniach, API a MCP. Tlačidlo funguje, keď sú zapnuté **Zapnúť API server** a **Povoliť prístup zo siete**. Keď aplikácia sleduje vzdialený bridge, odkaz vedie na nástenku toho počítača, s jeho adresou a tokenom len na čítanie; vzdialený bridge na to potrebuje **Povoliť zmeny**.

### TOWER Bridge Module {#bridge}

Ukazuje moduly nájdené na jednotlivých kanáloch I²C (vrátane Relay Module). TOWER LCD Module a TOWER Sensor Module sú v zozname s poznámkou **nie je podporovaný**: aplikácia ich nájde, ale nepoužíva. **Identifikovať** blikne LED na Bridge Module. **Hľadať znova** znova vyhľadá moduly. Keď je pripojený viac ako jeden Bridge Module, karta na to upozorní: aplikácia číta len jeden z nich, ten, ktorého LED blikne po **Identifikovať**. Ostatné odpojte, inak sa môžu zmiešať hodnoty z rôznych zostáv. Karta je na nástenke vždy posledná.

## Dáta {#data}

Ukazuje uložené hodnoty za rovnaké obdobia ako nástenka, 1 hodinu až 365 dní, alebo za vlastné obdobie ako tabuľku, najnovšie hore. Každý riadok je priemer za úsek, ktorý rastie s dĺžkou obdobia; aký je dlhý, hovorí riadok pod tabuľkou. **Exportovať CSV** a **Exportovať XLSX** uložia každú jednotlivú hodnotu zvoleného obdobia; súbory XLSX používajú váš formát dátumu a času. Súbory XLSX uvádzajú každý čas dvakrát, miestny a v UTC (stĺpec **Čas (UTC)**), takže hodinu, ktorá sa na konci letného času opakuje, možno rozlíšiť; v CSV nesie stĺpec `timestamp` posun od UTC. Exporty majú jeden riadok pre každé meranie a kanál I²C a jeden pre každé meranie ďalšieho senzora na kanáli (Humidity Tag vedľa Climate Module), ktorý pomenúva posledný stĺpec. Grafy sú na Nástenke. Keď aplikácia sleduje [vzdialený bridge](#remote-bridge), tabuľka, grafy, posledné upozornenia aj oba exporty pochádzajú z druhého počítača; súbory CSV sa uložia tak, ako ich zapíše on, s teplotou v jednotke nastavenej tam.

![Dáta](images/sk/data.webp)

## Upozornenia {#alerts}

Pre každú veličinu nastavte dolný limit (**Pod**) a horný limit (**Nad**). Keď hodnota opustí rozsah, dostanete oznámenie. Limity platia na oboch kanáloch; keď sa veličina meria na oboch, oznámenie uvádza modul.

![Limity upozornení](images/sk/alerts.webp)

- **Hysterézia:** o koľko sa hodnota musí vrátiť dovnútra limitu, kým upozornenie skončí, aby hodnota blízko limitu nespúšťala upozornenia znova a znova.
- **Opakovať po:** najkratší čas medzi dvoma oznámeniami pre rovnaký limit. Keď hodnota opustí rozsah znova skôr, oznámenie príde po uplynutí tohto času, ak je stále mimo rozsahu.
- **Oznámiť návrat do normy:** oznámi aj to, že hodnota je opäť v rozsahu.
- **Odpojenie zariadenia:** oznámi, keď minútu nepríde žiadne meranie.

![Ako funguje hysterézia](diagrams/hysteresis.svg)

V diagrame hodnota stúpne nad limit: upozornenie začne a príde oznámenie (červený zvonček). Pokles do pásma hysterézie ho neukončí. Upozornenie skončí, až keď hodnota klesne pod pásmo; ak je zapnuté **Oznámiť návrat do normy**, príde oznámenie (zelený zvonček).

Tlačidlo **Odoslať** pri položke Skúšobné oznámenie overí, že oznámenia prichádzajú. Na macOS si TOWER Bridge pri prvom spustení vyžiada povolenie na oznámenia; ak sú vypnuté, tlačidlo **Odoslať** na to upozorní a **Otvoriť nastavenia** otvorí miesto, kde ich zapnete. Nedávne upozornenia sú vypísané dole.

## Nastavenia {#settings}

- **Všeobecné:** vzhľad (podľa systému, svetlý, tmavý), jazyk, formát dátumu, formát času, desatinný oddeľovač (bodka alebo čiarka; voľba „Automaticky“ sa riadi jazykom), jednotka teploty, hodnota vedľa ikony v lište ponúk alebo oblasti oznámení a spúšťanie po prihlásení.
- **Bridge:** bridge na iných počítačoch, ktoré aplikácia môže sledovať, každý s vlastným názvom ([Vzdialený bridge](#remote-bridge)). Bridge Module pripojený k tomuto počítaču žiadne nastavenie nepotrebuje.
- **Meranie:** tlak na hladine mora pre odhad nadmorskej výšky a kanály I²C, na ktorých sa hľadajú senzory (voľba „Automaticky“ používa oba).
- **Dáta:** ako dlho sa hodnoty uchovávajú a kde je priečinok s dátami.
- **O aplikácii:** verzia a či vyšla novšia ([Aktualizácie](#updates)).

### Vzdialený bridge {#remote-bridge}

Bridge Module môže byť pripojený aj k inému počítaču, napríklad k Raspberry Pi, na ktorom beží `tower-bridge-cli run` ([Príkazový riadok](#cli)). Tam zastavte `run` a zapnite jeho API server s prístupom zo siete a so zmenami: `tower-bridge-cli config set api.enabled true` a to isté s `api.allow_lan` a `api.allow_control`. Zmeny dovolia tejto aplikácii prepínať relé, zapisovať NFC Tag a meniť limity upozornení. Prístupový token vypíše `tower-bridge-cli config get api.token`. Potom `run` znova spustite.

V tejto aplikácii otvorte Nastavenia, v časti Bridge kliknite na **Pridať bridge** a vyplňte polia **Názov** (napríklad Kancelária), **Adresa** (napríklad `raspberrypi.local`, s `:port`, ak to nie je 8180) a **Prístupový token**. Pridaný bridge sa sám nevyberie: vyberte ho v ponuke hore v bočnom paneli, kde **Tento počítač** znamená Bridge Module pripojený k tomuto počítaču. **Nájdené v sieti** v časti Bridge ukazuje počítače, ktorých API server sa v sieti ohlasuje (pozri [API a MCP](#api)); výber jedného ho pridá ako nový bridge s jeho IP adresou a portom, zadajte preto jeho prístupový token. Jeho IP adresa sa môže zmeniť, keď router pridelí novú; názov ako raspberrypi.local platí ďalej. Nástenka, relé, GPS, NFC a upozornenia potom fungujú rovnako ako s Bridge Module pri tomto počítači a aplikácia sa po výpadku spojenia sama znova pripojí. Históriu ukladá, limity upozornení stráži a do MQTT publikuje ten druhý počítač: limity zmenené tu sa uložia tam, interval merania sa nastavuje tam a časti Meranie, MQTT a API a MCP sú tu skryté.

Pre každý počítač pridajte jeden bridge, napríklad Kancelária a Sklad. Aplikácia sleduje len vybraný bridge; jeho názov je na začiatku oznámení, v ponuke v lište ponúk alebo v oblasti oznámení a pod nadpisom stránky Upozornenia. Názov nesmie byť prázdny ani rovnaký ako pri inom bridge. **Odobrať** bridge hneď a bez otázky zmaže zo zoznamu; ak bol vybraný, aplikácia sa vráti k tomuto počítaču. Výber zostane aj po reštarte aplikácie.

Pre šifrované spojenie tam pred spustením `run` zadajte ešte `tower-bridge-cli config set api.tls true`; jeho log a `tower-bridge-cli status` potom ukážu odtlačok certifikátu (SHA-256). Tu zapnite **Šifrované spojenie (HTTPS)** a ten odtlačok vložte do poľa **Odtlačok certifikátu**. Aplikácia sa pripojí len k vzdialenému bridge, ktorého certifikát mu zodpovedá, a inému nepošle nič, ani token. Keď sa certifikát neskôr zmení (lebo ho tam niekto zmazal a vytvoril znova), Nástenka hlási, že sa nezhoduje, kým nevložíte nový odtlačok; ak ho nikto nevymenil, môže spojenie niekto odpočúvať.

Bez HTTPS idú token aj dáta po sieti nešifrovane, preto vzdialený bridge používajte len v sieti, ktorej dôverujete. Spojenie zašifruje aj VPN ako Tailscale alebo WireGuard a dosiahne na vzdialený bridge aj mimo miestnej siete; adresou je potom jeho adresa vo VPN. Kým aplikácia sleduje vzdialený bridge, nebeží v nej API server, takže príkazy `tower-bridge-cli` na tomto počítači skončia s návratovým kódom 3.

### MQTT {#mqtt}

![Ako sa pripojí ďalší softvér](diagrams/integrations.svg)

MQTT je predvolene vypnuté. Po zapnutí aplikácia publikuje každú hodnotu do vášho vlastného brokera MQTT, napríklad Mosquitto alebo brokera v Home Assistant; sama broker neprevádzkuje. Zadajte **Adresa brokera** a podľa potreby port, TLS a prihlásenie. Zmeny platia hneď a aplikácia sa k brokeru sama znova pripojí, keď vypadne. Stav pod prepínačom hovorí, či je pripojená.

Každá hodnota sa publikuje ako retained správa pod predponou tém (predvolene `tower`) s kanálom I²C na konci: `tower/temperature/0`, `tower/humidity/0`, `tower/illuminance/0`, `tower/pressure/0` a `tower/altitude/0`. Senzory na kanáli 1 publikujú na `tower/temperature/1` a tak ďalej. TOWER CO2 Module publikuje na `tower/co2/0` (ppm), VOC-LP Tag alebo VOC Tag na `tower/voc/0` (ppb), VOC Tag aj na `tower/eco2/0` (ppm) a TOWER GPS Module na `tower/gps/0/latitude`, `/longitude`, `/altitude` a `/satellites`. Stav relé sa publikuje na `tower/relay/0` (kanál Relay Module) ako `true`, `false`, alebo `null`, kým nie je známy. `tower/status` hovorí `online`, kým aplikácia publikuje, a `offline`, keď prestane. Ďalší senzor veličiny na kanáli, napríklad Humidity Tag vedľa Climate Module, publikuje o úroveň nižšie s číslom od 1: `tower/humidity/0/1`. `tower/humidity/0` zostáva hodnotou Climate Module. Čísla idú podľa poradia čipov a ich adries, takže sa posunú, keď pribudne alebo zmizne senzor, ktorý je v tom poradí skôr.

So zapnutým **Povoliť ovládanie relé** prijíma relé `true` alebo `false` na `tower/relay/0/set` a impulz na `tower/relay/0/pulse`.

### API a MCP {#api}

Voliteľný miestny server ponúka REST API, metriky pre Prometheus a server MCP pre AI asistentov; predvolene je vypnutý. Zmeny, ako sú limity upozornení, prepínanie relé alebo zápis do NFC Tagu, vyžadujú **Povoliť zmeny**. Iné počítače musia posielať prístupový token uvedený v nastaveniach. **Token len na čítanie** smie len čítať živé hodnoty, históriu a upozornenia; **Nový** ho nahradí a starému ukončí prístup. So zapnutým **HTTPS** sa navyše musia pripojiť cez HTTPS; nastavenia ukazujú odtlačok certifikátu (SHA-256), ktorý vložte v Nastaveniach, Bridge na počítači, ktorý sa sem pripája. Certifikát je v priečinku s dátami ako `api-cert.pem` a `api-key.pem`; pre nový oba zmažte a API server vypnite a znova zapnite. Keď je zapnuté **Povoliť prístup zo siete** a **Ohlasovať v sieti** (predvolene zapnuté), nájdu ostatné počítače tento server v nastaveniach Bridge pod **Nájdené v sieti**.

### Nástenka v telefóne {#phone}

Telefón v rovnakej sieti môže ukázať živé hodnoty a grafy vo webovom prehliadači, bez aplikácie. V nastaveniach zapnite **Zapnúť API server** a **Povoliť prístup zo siete** a v telefóne otvorte `http://<adresa tohto počítača>:8180/#t=<token>`, kde za `#t=` je **Token len na čítanie** z nastavení. S `?metrics=temperature,humidity` za `/` ukáže stránka len tieto hodnoty. Stránka len číta: ukazuje hodnoty, grafy za zvolený rozsah a aktívne upozornenia, v jazyku a vo svetlom alebo tmavom režime telefónu. Otvorená môže byť najviac na 6 stránkach naraz, z jedného telefónu najviac na 2. Ktokoľvek, kto sa tagu dotkne alebo odkaz uvidí, môže v tej sieti čítať hodnoty. Odkaz s vybranými hodnotami len určuje, čo stránka ukáže: jeho token môže čítať aj ostatné. **Nový** pri tokene len na čítanie ukončí všetky odkazy so starým tokenom, preto potom odkaz na nástenku zapíšte na tag znova. So zapnutou voľbou **Nástenka bez tokenu** otvorí stránku bez tokenu ktokoľvek v tejto sieti a karta NFC vie zapísať odkaz bez neho. Bez tokenu sa nástenka otvorí len cez IP adresu, meno `.local` alebo názov počítača bez domény. Taká stránka len číta, ako token len na čítanie; zvyšok API, `/metrics` a MCP token naďalej potrebujú. Nie je čo obnovovať ani odvolávať: vypnutím voľby stránku pre telefóny bez tokenu zatvoríte. So zapnutým **HTTPS** začína odkaz `https://` a prehliadač telefónu varuje, že spojenie nie je súkromné, pretože si certifikát vytvoril tento počítač sám. Otvorte podrobnosti certifikátu a porovnajte začiatok a koniec jeho odtlačku SHA-256, napríklad prvé a posledné štyri dvojice znakov, s odtlačkom v nastaveniach v časti API a MCP. Pokračujte, len keď sa zhodujú. Bez HTTPS je spojenie nešifrované HTTP, preto ho používajte len v sieti, ktorej dôverujete. Stránka po otvorení token z adresy odstráni, takže záložka alebo ikona na ploche vytvorená z otvorenej stránky nefunguje: otvorte znova pôvodný odkaz. Tento odkaz môže niesť NFC Tag, pozrite [TOWER NFC Tag](#nfc). Telefóny otvárajú adresu zapísanú na tagu, preto dajte tomuto počítaču pevnú adresu alebo mu ju rezervujte v nastaveniach DHCP v routeri. Názvy končiace na `.local` v Androide spoľahlivo nefungujú.

### Aktualizácie {#updates}

Raz denne sa TOWER Bridge opýta GitHubu na najnovšiu verziu; nič ďalšie sa neodosiela. Keď vyjde novšia verzia, ponuka v lište ponúk alebo v oblasti oznámení začína položkou **Dostupná aktualizácia**, nástenka ukáže pruh s oznámením a raz príde upozornenie. **Stiahnuť** otvorí stránku verzie so súbormi a prehľadom zmien. Aplikácia sa sama neaktualizuje.

Novú verziu nainštalujete tak, že TOWER Bridge ukončíte z jeho ponuky a potom:

- **macOS:** otvorte nový súbor DMG a presuňte TOWER Bridge do priečinka Aplikácie, kde nahradí starú verziu.
- **Windows:** zmažte starý súbor EXE a spustite nový. V prenosnom režime dajte nový EXE vedľa priečinka `data`.
- **Linux:** zmažte starý súbor AppImage, novému nastavte právo na spustenie a spustite ho.

Keď starý súbor zmažete pred prvým spustením nového, prejde na nový aj **Spúšťať po prihlásení**. Nastavenia a história zostanú zachované.

Sekcia O aplikácii na konci nastavení ukazuje verziu, výsledok poslednej kontroly a tlačidlo **Skontrolovať teraz**. Dennú kontrolu zastavíte vypnutím **Kontrolovať aktualizácie**; **Skontrolovať teraz** funguje aj potom.

## Príkazový riadok {#cli}

`tower-bridge-cli` je verzia tejto aplikácie bez okna, pre terminál alebo počítač bez grafického prostredia, napríklad Raspberry Pi vedľa Bridge Module. Zdieľa s touto aplikáciou nastavenia aj históriu:

- samotné `tower-bridge-cli` otvorí nástenku v termináli: hodnoty s grafmi, relé, GPS, NFC, upozornenia a protokol;
- `status`, `watch`, `relay`, `gps`, `nfc` a `export` vypíšu to isté čo aplikácia, ako text alebo ako JSON pre skripty;
- `tower-bridge-cli run` robí to isté čo táto aplikácia, len bez okna: ukladá históriu, stráži limity upozornení, publikuje do MQTT a ponúka [API](#api).

Beží vždy len jedno z nich, pretože Bridge Module môže používať len jeden program. Keď beží táto aplikácia, príkazy idú cez jej API server, preto ho zapnite v časti [API a MCP](#api); prepínanie relé z príkazového riadka vyžaduje **Povoliť zmeny**. Úplný opis je v súbore docs/cli.md v zdrojovom kóde.

## Riešenie problémov {#troubleshooting}

- **Zariadenie nie je pripojené:** skontrolujte kábel USB. Zariadenie môže súčasne používať len jeden program, preto ukončite iné nástroje, ktoré ho môžu držať.
- **Už beží iný TOWER Bridge:** Bridge Module a údaje tejto aplikácie drží `tower-bridge-cli run` alebo jeho nástenka. Ukončite ho a spustite aplikáciu znova.
- **Vzdialený bridge nie je dostupný:** skontrolujte pole **Adresa**, či je druhý počítač zapnutý a či na ňom beží `tower-bridge-cli run` so zapnutými `api.enabled` a `api.allow_lan` ([Vzdialený bridge](#remote-bridge)).
- **Vzdialený bridge odmietol token:** na druhom počítači ho znova vypíšte príkazom `tower-bridge-cli config get api.token` a vložte do poľa **Prístupový token**.
- **Vzdialený bridge nepovoľuje zmeny:** zastavte tam `run`, spustite `tower-bridge-cli config set api.allow_control true` a `run` znova spustite.
- **Chýba oprávnenie (Linux):** nainštalujte [pravidlo udev](#install) a zariadenie znova pripojte.
- **Senzory sa nenašli:** skontrolujte, že sú moduly a tagy dobre zasunuté, a stlačte **Hľadať znova**. Kanály I²C nechajte na „Automaticky“, alebo nastavte kanál, ku ktorému sú pripojené.
- **Dve zariadenia na jednej adrese I²C:** Lux Meter Tag alebo Barometer Tag na rovnakom kanáli ako Climate Module používa adresu senzora modulu a oba dávajú zlé hodnoty. Pripojte tag na druhý kanál. Humidity Tag a Temperature Tag môžu zostať vedľa Climate Module R2. Do minúty od pripojenia (pri tagu pridanom za behu do 10 minút) aplikácia upozorní bannerom **Dve zariadenia na jednej adrese I²C**, ktorý uvedie senzor a kanál, na ktorý tag presunúť.
- **Stav relé je neznámy:** prepnite relé raz pomocou Aktivovať TRUE alebo Aktivovať FALSE.
- **Oznámenia neprichádzajú:** povoľte oznámenia pre TOWER Bridge v nastaveniach systému a použite **Odoslať** pri položke Skúšobné oznámenie.

## O aplikácii {#about}

TOWER Bridge je otvorený softvér pod licenciou MIT, © HARDWARIO a.s. Dokumentácia platformy TOWER je na [docs.hardwario.com/tower](https://docs.hardwario.com/tower/); hardvér kúpite v [online obchode HARDWARIO](https://www.hardwario.store/).

TOWER Bridge obsahuje softvér, písma, ikony a mapové údaje iných autorov; ich licencie nájdete v časti [Licencie tretích strán](#notices).
