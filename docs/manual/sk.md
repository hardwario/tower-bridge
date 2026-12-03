# Návod k aplikácii TOWER Bridge

TOWER Bridge zobrazuje hodnoty z modulu HARDWARIO TOWER Climate Module a senzorových tagov TOWER pripojených cez TOWER Bridge Module, ukladá ich históriu a ovláda TOWER Relay Module. Návod opisuje verziu {version}.

## Úvod {#introduction}

Potrebujete:

- **TOWER Bridge Module** pripojený k počítaču cez USB.
- **TOWER Climate Module** (revízia R1 alebo R2) pre teplotu, relatívnu vlhkosť, osvetlenie a atmosférický tlak.
- Voliteľne senzorové tagy TOWER, samostatne alebo vedľa Climate Module:
  - **TOWER Humidity Tag**
  - **TOWER Temperature Tag**
  - **TOWER Lux Meter Tag**
  - **TOWER Barometer Tag**
- Voliteľne **TOWER Relay Module**, bistabilné relé, ktoré ovládate z aplikácie.
- Voliteľne **TOWER NFC Tag**, ktorý odovzdá zvolenú webovú adresu telefónu, ktorý sa ho dotkne.
- Voliteľne **TOWER CO2 Module** (oxid uhličitý), **TOWER VOC-LP Tag** (prchavé organické látky) a **TOWER GPS Module** (poloha).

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

Ikona ukazuje aktuálnu hodnotu veličiny zvolenej v nastaveniach. Jej ponuka otvára nástenku, vypisuje všetky hodnoty a stav pripojenia, zapína a vypína **Spúšťať po prihlásení** a MQTT a ukončuje aplikáciu. Zatvorením okna nástenky aplikácia beží ďalej. Keď sa veličina meria na oboch kanáloch, ponuka ukazuje obe hodnoty, kanál 0 prvý. Keď vyjde novšia verzia TOWER Bridge, ponuka začína položkou **Dostupná aktualizácia**, ktorá otvorí jej stránku na stiahnutie ([Aktualizácie](#updates)).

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

Keď sa rovnaká veličina meria na oboch kanáloch, napríklad teplotu meria Climate Module aj Humidity Tag, panel ukazuje obe hodnoty, pre každý kanál čiaru vo vlastnej farbe a pod grafom pre každý z nich riadok s min, priemerom a max. Farebná bodka na začiatku riadku vyberá farbu jeho čiary a záhlavia stĺpcov zapínajú a vypínajú čiary min, priemeru a max. Kliknutím na názov riadku, napríklad *Humidity Tag*, jeho čiaru v grafe skryjete; riadok zošedne a ďalšie kliknutie čiaru vráti. Jedna čiara zostáva vždy. Rovnako keď jednu veličinu meria niekoľko senzorov na jednom kanáli, napríklad Humidity Tag alebo Temperature Tag vedľa Climate Module: každý má vlastnú čiaru pomenovanú podľa svojho modulu.

![Panel s dvoma zdrojmi](images/sk/chart.webp)

### Relay Module {#relay}

![Panel Relay Module](images/sk/relay.webp)

Relé je bistabilné, takže si polohu drží aj bez napájania. Jeho stav je **TRUE** (zelená LED na module) alebo **FALSE** (červená LED). Po výpadku napájania aplikácia polohu nepozná; stav je **Neznámy**, kým relé raz neprepnete.

![Stavy relé](diagrams/relay-states.svg)

- **Aktivovať TRUE** a **Aktivovať FALSE** relé prepnú.
- **Impulz TRUE** a **Impulz FALSE** prepnú do daného stavu na čas nastavený v poli **Dĺžka impulzu** (0,5 s až 1 hodina, predvolene 2 s) a potom späť. Tlačidlo sa počas impulzu vypĺňa. Ďalším kliknutím impulz predčasne ukončíte.

![Impulz do stavu TRUE](diagrams/relay-pulse.svg)

### TOWER LCD Module {#lcd}

![Panel Tlačidlá a LED](images/sk/lcd.webp)

Panel **Tlačidlá a LED** sa zobrazí, keď je pripojený TOWER LCD Module. Cez Bridge Module aplikácia ovláda RGB LED modulu. Šesť LED zdieľa tri farebné linky, takže všetky svietia rovnakou farbou: červenou, zelenou, modrou, žltou, azúrovou, purpurovou, bielou, alebo sú vypnuté. Jas nastaviť nejde.

- Kliknutím na farbu ju nastavíte. **Blikať** rozbliká LED raz za sekundu.
- Kým je aktívne upozornenie, LED bliká načerveno bez ohľadu na nastavenie a po skončení alebo potvrdení upozornenia sa vráti k vašej voľbe (pozri [LCD Module](#lcd-settings) v nastaveniach). Panel to oznámi.
- LED zhasne, keď sa TOWER Bridge ukončí.
- Displej a jeho podsvietenie použiť nejde: displej potrebuje Core Module, ktorý Bridge Module nenahradí.

To isté zvládne príkazový riadok (`tower-bridge-cli lcd led red --blink`) a s voľbou **Povoliť zmeny** aj REST API a MCP.

Dve tlačidlá modulu aplikácia číta asi desaťkrát za sekundu. Stlačenie, ktoré pustíte do jednej sekundy, je **stlačenie**; tlačidlo držané celú sekundu je **podržanie**, ktoré sa ohlási raz, keď sekunda uplynie. Čo ktoré urobí, nastavíte v [LCD Module](#lcd-settings) v nastaveniach. Veľmi krátke ťuknutia (kratšie ako približne desatina sekundy) môžu uniknúť, rovnako ako stlačenia počas hľadania modulov, ktoré trvá asi sekundu a beží raz za minútu.

Svetelný senzor modulu meria svetlo v miestnosti ako samostatný senzor (`apds9960-39`): jeho čiara sa objaví v grafe osvetlenia vedľa čiary Climate Module a na kanáli bez iného svetelného senzora je jeho hodnota svetlom kanála. Zatiaľ sú hodnoty len približné: prevod na lux ešte nebol overený voči referenčnému senzoru.

**Gestá a priblíženie** sú vypnuté, kým v nastaveniach v [LCD Module](#lcd-settings) nezapnete **Čítať gestá a priblíženie**. Potom je mávnutie rukou nad snímačom nahor, nadol, doľava alebo doprava gesto a ruka držaná nad snímačom celú sekundu je **priblíženie** (a po odtiahnutí ruky **vzdialenie**). Každé z nich môže urobiť, čo nastavíte, rovnako ako stlačenie tlačidla. Čítanie snímača viac zamestná Bridge Module a mierne predĺži meranie, a kým je ruka nad snímačom, svetlo nemá hodnotu. Veľmi rýchle mávnutie môže uniknúť.

### CO₂ a VOC {#air}

Panely CO₂ a VOC sa objavia, keď je pripojený TOWER CO2 Module alebo VOC-LP Tag.

- **CO₂** v ppm. Prvá hodnota príde asi minútu po spustení, kým modul nabíja kondenzátor; potom sa meria pri každom meraní, najviac každých 16 sekúnd. Hodnota je filtrovaná od šumu a korigovaná na tlak vzduchu podľa barometra, ak je pripojený. Senzor si každých 8 dní sám opraví základnú líniu, preto miestnosť občas vyvetrajte; po novom štarte sa hodnoty ustália v priebehu niekoľkých dní.
- **VOC** (prchavé organické látky celkom) v ppb, meria sa každých 30 sekúnd. Prvé hodnoty prídu asi po piatich minútach zahrievania. S vlhkomerom na rovnakom kanáli sa hodnota koriguje na vlhkosť.

Oba senzory si naučené hodnoty pamätajú aj po reštarte aplikácie.

### GPS {#gps}

![Karta GPS](images/sk/gps.webp)

Karta GPS sa objaví, keď je pripojený TOWER GPS Module. Ukazuje, či má prijímač určenú polohu a koľko družíc používa; s určenou polohou aj súradnice, ich presnosť, nadmorskú výšku a čas z družíc. Mapa vedľa funguje aj bez internetu: štáty, rieky, jazerá a mestá, poloha je červená bodka. Ťahaním sa po nej posuniete, priblížite ju tlačidlami + a −, klávesom Ctrl/⌘ s kolieskom myši alebo zovretím prstov; po posunutí mapy pribudne tretie tlačidlo, ktoré vráti polohu doprostred. Ulice ukáže **Zobraziť na mape**, ktoré otvorí polohu v OpenStreetMap. Prvé určenie polohy môže trvať niekoľko minút a potrebuje výhľad na oblohu; so získanou polohou sa na module rozsvieti zelená LED.

### TOWER NFC Tag {#nfc}

TOWER NFC Tag uchováva webovú adresu. Telefón, ktorý sa ho dotkne, ju otvorí, napríklad stránku o miestnosti alebo zariadení. Karta sa objaví, keď je tag pripojený, a ukazuje adresu na tagu. Napíšte novú a stlačte **Zapísať**; bez `https://` sa doplní sama. Zmestia sa adresy do 240 znakov.

### TOWER Bridge Module {#bridge}

Ukazuje moduly nájdené na jednotlivých kanáloch I²C (vrátane Relay Module). **Identifikovať** blikne LED na Bridge Module. **Hľadať znova** znova vyhľadá moduly. Keď je pripojený viac ako jeden Bridge Module, karta na to upozorní: aplikácia číta len jeden z nich, ten, ktorého LED blikne po **Identifikovať**. Ostatné odpojte, inak sa môžu zmiešať hodnoty z rôznych zostáv. Karta je na nástenke vždy posledná.

## Dáta {#data}

Ukazuje uložené hodnoty za rovnaké obdobia ako nástenka, 1 hodinu až 365 dní, alebo za vlastné obdobie ako tabuľku, najnovšie hore. Každý riadok je priemer za úsek, ktorý rastie s dĺžkou obdobia; aký je dlhý, hovorí riadok pod tabuľkou. **Exportovať CSV** a **Exportovať XLSX** uložia každú jednotlivú hodnotu zvoleného obdobia; súbory XLSX používajú váš formát dátumu a času. Exporty majú jeden riadok pre každé meranie a kanál I²C. Grafy sú na Nástenke. Ďalší senzor na kanáli (Humidity Tag vedľa Climate Module) má vlastné riadky; posledné dva stĺpce uvádzajú senzor a modul.

![Dáta](images/sk/data.webp)

## Upozornenia {#alerts}

Pre každú veličinu nastavte dolný limit (**Pod**) a horný limit (**Nad**). Keď hodnota opustí rozsah, dostanete oznámenie. Limity platia na oboch kanáloch; keď sa veličina meria na oboch, oznámenie uvádza modul. Platia aj pre každý ďalší senzor na kanáli a jeho oznámenie uvádza jeho modul.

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
- **Meranie:** tlak na hladine mora pre odhad nadmorskej výšky a kanály I²C, na ktorých sa hľadajú senzory (voľba „Automaticky“ používa oba). **Climate Module R1, alebo tagy** určuje pre každý kanál, ako sa volajú čipy Climate Module R1: Humidity, Temperature, Lux Meter a Barometer Tag spolu vyzerajú presne ako on. Voľba „Automaticky“ považuje všetky štyri spolu za Climate Module R1.
- **Dáta:** ako dlho sa hodnoty uchovávajú a kde je priečinok s dátami.
- **O aplikácii:** verzia a či vyšla novšia ([Aktualizácie](#updates)).

### MQTT {#mqtt}

![Ako sa pripojí ďalší softvér](diagrams/integrations.svg)

MQTT je predvolene vypnuté. Po zapnutí aplikácia publikuje každú hodnotu do vášho vlastného brokera MQTT, napríklad Mosquitto alebo brokera v Home Assistant; sama broker neprevádzkuje. Zadajte **Adresa brokera** a podľa potreby port, TLS a prihlásenie. Zmeny platia hneď a aplikácia sa k brokeru sama znova pripojí, keď vypadne. Stav pod prepínačom hovorí, či je pripojená.

Každá hodnota sa publikuje ako retained správa pod predponou tém (predvolene `tower`) s kanálom I²C na konci: `tower/temperature/0`, `tower/humidity/0`, `tower/illuminance/0`, `tower/pressure/0` a `tower/altitude/0`. Senzory na kanáli 1 publikujú na `tower/temperature/1` a tak ďalej. TOWER CO2 Module publikuje na `tower/co2/0` (ppm), VOC-LP Tag na `tower/voc/0` (ppb) a TOWER GPS Module na `tower/gps/0/latitude`, `/longitude`, `/altitude` a `/satellites`. Stav relé sa publikuje na `tower/relay/0` (kanál Relay Module) ako `true`, `false`, alebo `null`, kým nie je známy. `tower/status` hovorí `online`, kým aplikácia publikuje, a `offline`, keď prestane. Každý senzor publikuje aj o úroveň nižšie, pomenovaný podľa čipu a adresy, napríklad `tower/humidity/0/sht20-40` pre Humidity Tag vedľa Climate Module; `tower/humidity/0` ďalej nesie hodnotu Climate Module.

So zapnutým **Povoliť ovládanie relé** prijíma relé `true` alebo `false` na `tower/relay/0/set` a impulz na `tower/relay/0/pulse`.

### API a MCP {#api}

Voliteľný miestny server ponúka REST API, metriky pre Prometheus a server MCP pre AI asistentov; predvolene je vypnutý. Zmeny, ako sú limity upozornení, prepínanie relé alebo zápis do NFC Tagu, vyžadujú **Povoliť zmeny**. Iné počítače musia posielať prístupový token uvedený v nastaveniach.

### LCD Module {#lcd-settings}

**Signalizovať upozornenia LED** (predvolene zapnuté) rozbliká LED modulu TOWER LCD Module načerveno, kým je aktívne a nepotvrdené upozornenie, a to po dobu, keď TOWER Bridge beží.

Pod tým nastavíte, čo robí ktoré tlačidlo: **Ľavé tlačidlo, stlačenie**, **Ľavé tlačidlo, podržanie**, **Pravé tlačidlo, stlačenie** a **Pravé tlačidlo, podržanie**. Každé môže nerobiť nič, prepnúť relé modulu Relay Module (aktivovať TRUE alebo FALSE, alebo impulz dĺžky nastavenej pri relé), potvrdiť upozornenia, alebo **Označiť v dátach**. Potvrdenie zastaví blikanie LED; upozornenia zostanú aktívne a nové upozornenie LED rozbliká znova. Značka je tenká zvislá čiara v grafoch na Nástenke a každé stlačenie, nech robí čokoľvek, sa navyše uloží, zapíše do logu a odošle na MQTT (`tower/button/0/left` a `.../right`). Tlačidlá fungujú tak, ako ich tu nastavíte, bez ohľadu na **Povoliť zmeny** a **Povoliť ovládanie relé**.

**Čítať gestá a priblíženie** (predvolene vypnuté) zapne čítanie mávnutí a ruky nad snímačom. Potom pribudne šesť riadkov: **Mávnutie nahor**, **Mávnutie nadol**, **Mávnutie doľava**, **Mávnutie doprava**, **Ruka nad snímačom 1 s** a **Ruka preč**, každý s rovnakou ponukou akcií ako tlačidlá. Ukladajú sa, zapisujú do logu a odosielajú na MQTT ako stlačenia (`tower/gesture/0` a `tower/proximity/0`).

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
- `status`, `watch`, `relay`, `gps`, `lcd`, `nfc` a `export` vypíšu to isté čo aplikácia, ako text alebo ako JSON pre skripty;
- `tower-bridge-cli run` robí to isté čo táto aplikácia, len bez okna: ukladá históriu, stráži limity upozornení, publikuje do MQTT a ponúka [API](#api).

Beží vždy len jedno z nich, pretože Bridge Module môže používať len jeden program. Keď beží táto aplikácia, príkazy idú cez jej API server, preto ho zapnite v časti [API a MCP](#api); prepínanie relé z príkazového riadka vyžaduje **Povoliť zmeny**. Úplný opis je v súbore docs/cli.md v zdrojovom kóde.

## Riešenie problémov {#troubleshooting}

- **Zariadenie nie je pripojené:** skontrolujte kábel USB. Zariadenie môže súčasne používať len jeden program, preto ukončite iné nástroje, ktoré ho môžu držať.
- **Už beží iný TOWER Bridge:** Bridge Module a údaje tejto aplikácie drží `tower-bridge-cli run` alebo jeho nástenka. Ukončite ho a spustite aplikáciu znova.
- **Chýba oprávnenie (Linux):** nainštalujte [pravidlo udev](#install) a zariadenie znova pripojte.
- **Senzory sa nenašli:** skontrolujte, že sú moduly a tagy dobre zasunuté, a stlačte **Hľadať znova**. Kanály I²C nechajte na „Automaticky“, alebo nastavte kanál, ku ktorému sú pripojené.
- **Dve zariadenia na jednej adrese I²C:** Lux Meter Tag alebo Barometer Tag na rovnakom kanáli ako Climate Module používa rovnakú adresu ako senzor modulu a obidva dávajú poškodené hodnoty. Presuňte tag na druhý kanál. Humidity Tag a Temperature Tag môžu zostať vedľa Climate Module R2.
- **Stav relé je neznámy:** prepnite relé raz pomocou Aktivovať TRUE alebo Aktivovať FALSE.
- **Oznámenia neprichádzajú:** povoľte oznámenia pre TOWER Bridge v nastaveniach systému a použite **Odoslať** pri položke Skúšobné oznámenie.

## O aplikácii {#about}

TOWER Bridge je otvorený softvér pod licenciou MIT, © HARDWARIO a.s. Dokumentácia platformy TOWER je na [docs.hardwario.com/tower](https://docs.hardwario.com/tower/); hardvér kúpite v [online obchode HARDWARIO](https://www.hardwario.store/).

TOWER Bridge obsahuje softvér, písma, ikony a mapové údaje iných autorov; ich licencie nájdete v časti [Licencie tretích strán](#notices).
