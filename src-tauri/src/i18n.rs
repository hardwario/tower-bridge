//! Translations for texts produced by the backend: tray menu, notifications
//! and native dialogs. The dashboard has its own dictionaries (`src/lib/i18n`).
//!
//! Placeholders are written as `{name}` and filled with [`fill`].

use std::sync::OnceLock;

use serde::Serialize;
use tower_bridge_core::model::Metric;

use crate::settings::LanguagePref;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    En,
    Cs,
    Sk,
    De,
    Pl,
}

impl Lang {
    pub fn from_code(code: &str) -> Option<Lang> {
        let primary = code.split(['-', '_']).next()?.to_ascii_lowercase();
        Some(match primary.as_str() {
            "en" => Lang::En,
            "cs" => Lang::Cs,
            "sk" => Lang::Sk,
            "de" => Lang::De,
            "pl" => Lang::Pl,
            _ => return None,
        })
    }

    /// Supported language of the operating system (English otherwise).
    pub fn system() -> Lang {
        static SYSTEM: OnceLock<Lang> = OnceLock::new();
        *SYSTEM.get_or_init(|| {
            sys_locale::get_locales()
                .find_map(|l| Lang::from_code(&l))
                .unwrap_or(Lang::En)
        })
    }

    pub fn effective(pref: LanguagePref) -> Lang {
        match pref {
            LanguagePref::System => Lang::system(),
            LanguagePref::En => Lang::En,
            LanguagePref::Cs => Lang::Cs,
            LanguagePref::Sk => Lang::Sk,
            LanguagePref::De => Lang::De,
            LanguagePref::Pl => Lang::Pl,
        }
    }

    pub fn decimal_comma(self) -> bool {
        self != Lang::En
    }

    pub fn tr(self) -> &'static Tr {
        match self {
            Lang::En => &EN,
            Lang::Cs => &CS,
            Lang::Sk => &SK,
            Lang::De => &DE,
            Lang::Pl => &PL,
        }
    }
}

/// Language currently configured in the app.
pub fn current(app: &tauri::AppHandle) -> Lang {
    use tauri::Manager;
    app.try_state::<crate::state::AppState>()
        .map(|s| Lang::effective(s.settings().language))
        .unwrap_or_else(Lang::system)
}

/// Replace `{name}` placeholders.
pub fn fill(template: &str, vars: &[(&str, &str)]) -> String {
    let mut out = template.to_string();
    for (k, v) in vars {
        out = out.replace(&format!("{{{k}}}"), v);
    }
    out
}

fn metric_index(m: Metric) -> usize {
    match m {
        Metric::Temperature => 0,
        Metric::Humidity => 1,
        Metric::Illuminance => 2,
        Metric::Pressure => 3,
        Metric::Co2 => 4,
        Metric::Voc => 5,
        Metric::Eco2 => 6,
    }
}

#[derive(Debug)]
pub struct Tr {
    metrics: [&'static str; 7],
    high: [&'static str; 7],
    low: [&'static str; 7],
    pub back_to_normal: &'static str,
    pub above_limit: &'static str,
    pub below_limit: &'static str,
    pub within_limits: &'static str,
    pub open_dashboard: &'static str,
    pub open_at_login: &'static str,
    pub mqtt_error: &'static str,
    pub mqtt_connecting: &'static str,
    pub quit: &'static str,
    pub searching: &'static str,
    pub measuring: &'static str,
    pub updated: &'static str,
    pub not_connected: &'static str,
    pub no_permission: &'static str,
    pub i2c_dev_missing: &'static str,
    pub busy: &'static str,
    pub bridge_error: &'static str,
    pub remote_unreachable: &'static str,
    pub remote_unauthorized: &'static str,
    pub remote_error: &'static str,
    pub remote_own_address: &'static str,
    pub remote_untrusted: &'static str,
    pub no_module: &'static str,
    /// The tray status while several bridges are plugged in.
    pub several_bridges: &'static str,
    pub lost_title: &'static str,
    pub lost_body: &'static str,
    pub remote_lost: &'static str,
    pub reconnected_title: &'static str,
    pub reconnected_body: &'static str,
    pub test_body: &'static str,
    /// The tray item while a newer version is known; `{version}` is it.
    pub update_available: &'static str,
    pub update_title: &'static str,
    pub update_body: &'static str,
    #[cfg_attr(not(windows), allow(dead_code))]
    pub webview2_missing: &'static str,
    #[cfg_attr(not(windows), allow(dead_code))]
    pub download: &'static str,
    #[cfg_attr(not(windows), allow(dead_code))]
    pub cancel: &'static str,
    pub export_title: &'static str,
    pub xlsx_sheet: &'static str,
    pub xlsx_time: &'static str,
    pub xlsx_time_utc: &'static str,
    pub xlsx_device: &'static str,
    pub xlsx_channel: &'static str,
    pub xlsx_sensor: &'static str,
    /// A channel in notification titles, `{n}` its number.
    pub channel_n: &'static str,
    pub altitude: &'static str,
    pub move_to_applications: &'static str,
    pub login_in_dev_instance: &'static str,
    pub cannot_save_settings: &'static str,
    pub cannot_start: &'static str,
    /// Another instance (the CLI's service) holds the data folder.
    pub already_running: &'static str,
    /// The same, when the holder cannot be told (Windows).
    pub already_running_other: &'static str,
}

impl Tr {
    pub fn metric(&self, m: Metric) -> &'static str {
        self.metrics[metric_index(m)]
    }

    pub fn high(&self, m: Metric) -> &'static str {
        self.high[metric_index(m)]
    }

    pub fn low(&self, m: Metric) -> &'static str {
        self.low[metric_index(m)]
    }
}

static EN: Tr = Tr {
    metrics: [
        "Temperature",
        "Humidity",
        "Illuminance",
        "Pressure",
        "CO₂",
        "VOC",
        "eCO₂",
    ],
    high: [
        "High temperature",
        "High humidity",
        "High illuminance",
        "High pressure",
        "High CO₂",
        "High VOC",
        "High eCO₂",
    ],
    low: [
        "Low temperature",
        "Low humidity",
        "Low illuminance",
        "Low pressure",
        "Low CO₂",
        "Low VOC",
        "Low eCO₂",
    ],
    back_to_normal: "{metric} is back to normal",
    above_limit: "{value} is above the {limit} limit.",
    below_limit: "{value} is below the {limit} limit.",
    within_limits: "{value} is within limits again.",
    open_dashboard: "Open Dashboard…",
    open_at_login: "Open at Login",
    mqtt_error: "error",
    mqtt_connecting: "connecting…",
    quit: "Quit TOWER Bridge",
    searching: "Searching for TOWER Bridge…",
    measuring: "Measuring…",
    updated: "Updated {time}",
    not_connected: "TOWER Bridge not connected",
    no_permission: "No permission to open the bridge (see the manual)",
    i2c_dev_missing: "Kernel module i2c-dev not loaded (see the manual)",
    busy: "Bridge is used by another program",
    bridge_error: "Bridge error, reconnecting…",
    remote_unreachable: "Remote bridge not reachable",
    remote_unauthorized: "Remote bridge refused the token",
    remote_error: "Remote bridge error",
    remote_own_address: "Remote bridge address is this computer",
    remote_untrusted: "Remote bridge certificate not trusted",
    no_module: "No sensors found",
    several_bridges: "⚠ More than one TOWER Bridge Module connected",
    lost_title: "TOWER Bridge disconnected",
    lost_body: "No measurements for a minute. Check the USB connection.",
    remote_lost: "No measurements for a minute. The remote bridge is not reachable.",
    reconnected_title: "TOWER Bridge reconnected",
    reconnected_body: "Measurements have resumed.",
    test_body: "Notifications are working. You will be alerted when a value crosses a limit.",
    update_available: "Update Available: {version}…",
    update_title: "Update available: {version}",
    update_body: "A new version of TOWER Bridge is ready to download.",
    webview2_missing: "The dashboard needs the Microsoft Edge WebView2 Runtime, which is not installed.\n\n\
The tray icon keeps working. Download WebView2 now?",
    download: "Download",
    cancel: "Cancel",
    export_title: "Export readings",
    xlsx_sheet: "Readings",
    xlsx_time: "Time",
    xlsx_time_utc: "Time (UTC)",
    xlsx_device: "Device",
    xlsx_channel: "I²C channel",
    xlsx_sensor: "Sensor",
    channel_n: "channel {n}",
    altitude: "Altitude",
    move_to_applications: "Move TOWER Bridge to the Applications folder before enabling Open at Login.",
    login_in_dev_instance: "A development instance (simulated TOWER Bridge or another data folder) cannot open at login.",
    cannot_save_settings: "Cannot save settings: {error}",
    cannot_start: "TOWER Bridge cannot start.\n\n{error}",
    already_running: "Another TOWER Bridge is already running: {holder}. Stop it and start the app again.",
    already_running_other: "Another TOWER Bridge is already running with the same data. Stop it and start the app again.",
};

static CS: Tr = Tr {
    metrics: [
        "Teplota",
        "Vlhkost",
        "Osvětlení",
        "Tlak",
        "CO₂",
        "VOC",
        "eCO₂",
    ],
    high: [
        "Vysoká teplota",
        "Vysoká vlhkost",
        "Vysoké osvětlení",
        "Vysoký tlak",
        "Vysoká koncentrace CO₂",
        "Vysoká koncentrace VOC",
        "Vysoká koncentrace eCO₂",
    ],
    low: [
        "Nízká teplota",
        "Nízká vlhkost",
        "Nízké osvětlení",
        "Nízký tlak",
        "Nízká koncentrace CO₂",
        "Nízká koncentrace VOC",
        "Nízká koncentrace eCO₂",
    ],
    back_to_normal: "{metric} je opět v normě",
    above_limit: "{value} je nad limitem {limit}.",
    below_limit: "{value} je pod limitem {limit}.",
    within_limits: "{value} je opět v povoleném rozsahu.",
    open_dashboard: "Otevřít nástěnku…",
    open_at_login: "Spouštět po přihlášení",
    mqtt_error: "chyba",
    mqtt_connecting: "připojování…",
    quit: "Ukončit TOWER Bridge",
    searching: "Hledám TOWER Bridge…",
    measuring: "Měřím…",
    updated: "Aktualizováno {time}",
    not_connected: "TOWER Bridge není připojen",
    no_permission: "Chybí oprávnění k zařízení (viz Návod)",
    i2c_dev_missing: "Modul jádra i2c-dev není načten (viz Návod)",
    busy: "Zařízení používá jiný program",
    bridge_error: "Chyba zařízení, připojuji znovu…",
    remote_unreachable: "Vzdálený bridge není dostupný",
    remote_unauthorized: "Vzdálený bridge odmítl token",
    remote_error: "Chyba vzdáleného bridge",
    remote_own_address: "Adresa vzdáleného bridge je tento počítač",
    remote_untrusted: "Certifikát vzdáleného bridge není důvěryhodný",
    no_module: "Senzory nenalezeny",
    several_bridges: "⚠ Je připojen více než jeden TOWER Bridge Module",
    lost_title: "TOWER Bridge odpojen",
    lost_body: "Už minutu žádné měření. Zkontrolujte připojení USB.",
    remote_lost: "Už minutu žádné měření. Vzdálený bridge není dostupný.",
    reconnected_title: "TOWER Bridge znovu připojen",
    reconnected_body: "Měření pokračuje.",
    test_body: "Oznámení fungují. Upozorníme vás, když hodnota překročí limit.",
    update_available: "Dostupná aktualizace: {version}…",
    update_title: "Dostupná aktualizace: {version}",
    update_body: "Nová verze TOWER Bridge je připravena ke stažení.",
    webview2_missing: "Okno aplikace potřebuje Microsoft Edge WebView2 Runtime, který není nainstalován.\n\n\
Ikona v oznamovací oblasti funguje dál. Stáhnout WebView2 nyní?",
    download: "Stáhnout",
    cancel: "Zrušit",
    export_title: "Export měření",
    xlsx_sheet: "Měření",
    xlsx_time: "Čas",
    xlsx_time_utc: "Čas (UTC)",
    xlsx_device: "Zařízení",
    xlsx_channel: "Kanál I²C",
    xlsx_sensor: "Senzor",
    channel_n: "kanál {n}",
    altitude: "Nadmořská výška",
    move_to_applications: "Před zapnutím spouštění po přihlášení přesuňte TOWER Bridge do složky Aplikace.",
    login_in_dev_instance: "Vývojová instance (simulovaný TOWER Bridge nebo jiná složka dat) se nemůže spouštět po přihlášení.",
    cannot_save_settings: "Nastavení nelze uložit: {error}",
    cannot_start: "TOWER Bridge nelze spustit.\n\n{error}",
    already_running: "Už běží jiný TOWER Bridge: {holder}. Ukončete ho a spusťte aplikaci znovu.",
    already_running_other: "Už běží jiný TOWER Bridge se stejnými daty. Ukončete ho a spusťte aplikaci znovu.",
};

static SK: Tr = Tr {
    metrics: [
        "Teplota",
        "Vlhkosť",
        "Osvetlenie",
        "Tlak",
        "CO₂",
        "VOC",
        "eCO₂",
    ],
    high: [
        "Vysoká teplota",
        "Vysoká vlhkosť",
        "Vysoké osvetlenie",
        "Vysoký tlak",
        "Vysoká koncentrácia CO₂",
        "Vysoká koncentrácia VOC",
        "Vysoká koncentrácia eCO₂",
    ],
    low: [
        "Nízka teplota",
        "Nízka vlhkosť",
        "Nízke osvetlenie",
        "Nízky tlak",
        "Nízka koncentrácia CO₂",
        "Nízka koncentrácia VOC",
        "Nízka koncentrácia eCO₂",
    ],
    back_to_normal: "{metric} je opäť v norme",
    above_limit: "{value} je nad limitom {limit}.",
    below_limit: "{value} je pod limitom {limit}.",
    within_limits: "{value} je opäť v povolenom rozsahu.",
    open_dashboard: "Otvoriť nástenku…",
    open_at_login: "Spúšťať po prihlásení",
    mqtt_error: "chyba",
    mqtt_connecting: "pripájanie…",
    quit: "Ukončiť TOWER Bridge",
    searching: "Hľadám TOWER Bridge…",
    measuring: "Meriam…",
    updated: "Aktualizované {time}",
    not_connected: "TOWER Bridge nie je pripojený",
    no_permission: "Chýba oprávnenie k zariadeniu (pozrite Návod)",
    i2c_dev_missing: "Modul jadra i2c-dev nie je načítaný (pozrite Návod)",
    busy: "Zariadenie používa iný program",
    bridge_error: "Chyba zariadenia, pripájam znova…",
    remote_unreachable: "Vzdialený bridge nie je dostupný",
    remote_unauthorized: "Vzdialený bridge odmietol token",
    remote_error: "Chyba vzdialeného bridge",
    remote_own_address: "Adresa vzdialeného bridge je tento počítač",
    remote_untrusted: "Certifikát vzdialeného bridge nie je dôveryhodný",
    no_module: "Senzory sa nenašli",
    several_bridges: "⚠ Je pripojený viac ako jeden TOWER Bridge Module",
    lost_title: "TOWER Bridge odpojený",
    lost_body: "Už minútu žiadne meranie. Skontrolujte pripojenie USB.",
    remote_lost: "Už minútu žiadne meranie. Vzdialený bridge nie je dostupný.",
    reconnected_title: "TOWER Bridge znova pripojený",
    reconnected_body: "Meranie pokračuje.",
    test_body: "Oznámenia fungujú. Upozorníme vás, keď hodnota prekročí limit.",
    update_available: "Dostupná aktualizácia: {version}…",
    update_title: "Dostupná aktualizácia: {version}",
    update_body: "Nová verzia TOWER Bridge je pripravená na stiahnutie.",
    webview2_missing: "Okno aplikácie potrebuje Microsoft Edge WebView2 Runtime, ktorý nie je nainštalovaný.\n\n\
Ikona v oblasti oznámení funguje ďalej. Stiahnuť WebView2 teraz?",
    download: "Stiahnuť",
    cancel: "Zrušiť",
    export_title: "Export meraní",
    xlsx_sheet: "Merania",
    xlsx_time: "Čas",
    xlsx_time_utc: "Čas (UTC)",
    xlsx_device: "Zariadenie",
    xlsx_channel: "Kanál I²C",
    xlsx_sensor: "Senzor",
    channel_n: "kanál {n}",
    altitude: "Nadmorská výška",
    move_to_applications: "Pred zapnutím spúšťania po prihlásení presuňte TOWER Bridge do priečinka Aplikácie.",
    login_in_dev_instance: "Vývojová inštancia (simulovaný TOWER Bridge alebo iný priečinok údajov) sa nemôže spúšťať po prihlásení.",
    cannot_save_settings: "Nastavenia nie je možné uložiť: {error}",
    cannot_start: "TOWER Bridge sa nedá spustiť.\n\n{error}",
    already_running: "Už beží iný TOWER Bridge: {holder}. Ukončite ho a spustite aplikáciu znova.",
    already_running_other: "Už beží iný TOWER Bridge s rovnakými údajmi. Ukončite ho a spustite aplikáciu znova.",
};

static DE: Tr = Tr {
    metrics: [
        "Temperatur",
        "Luftfeuchtigkeit",
        "Beleuchtungsstärke",
        "Luftdruck",
        "CO₂",
        "VOC",
        "eCO₂",
    ],
    high: [
        "Hohe Temperatur",
        "Hohe Luftfeuchtigkeit",
        "Hohe Beleuchtungsstärke",
        "Hoher Luftdruck",
        "Hoher CO₂-Wert",
        "Hoher VOC-Wert",
        "Hoher eCO₂-Wert",
    ],
    low: [
        "Niedrige Temperatur",
        "Niedrige Luftfeuchtigkeit",
        "Niedrige Beleuchtungsstärke",
        "Niedriger Luftdruck",
        "Niedriger CO₂-Wert",
        "Niedriger VOC-Wert",
        "Niedriger eCO₂-Wert",
    ],
    back_to_normal: "{metric} wieder normal",
    above_limit: "{value} liegt über dem Grenzwert von {limit}.",
    below_limit: "{value} liegt unter dem Grenzwert von {limit}.",
    within_limits: "{value} liegt wieder im zulässigen Bereich.",
    open_dashboard: "Dashboard öffnen…",
    open_at_login: "Bei Anmeldung öffnen",
    mqtt_error: "Fehler",
    mqtt_connecting: "Verbindung wird hergestellt…",
    quit: "TOWER Bridge beenden",
    searching: "TOWER Bridge wird gesucht…",
    measuring: "Messung läuft…",
    updated: "Aktualisiert {time}",
    not_connected: "TOWER Bridge nicht verbunden",
    no_permission: "Keine Berechtigung für das Gerät (siehe Handbuch)",
    i2c_dev_missing: "Kernelmodul i2c-dev nicht geladen (siehe Handbuch)",
    busy: "Gerät wird von einem anderen Programm verwendet",
    bridge_error: "Gerätefehler, Verbindung wird wiederhergestellt…",
    remote_unreachable: "Entfernte Bridge nicht erreichbar",
    remote_unauthorized: "Entfernte Bridge hat das Token abgelehnt",
    remote_error: "Fehler der entfernten Bridge",
    remote_own_address: "Adresse der entfernten Bridge ist dieser Computer",
    remote_untrusted: "Zertifikat der entfernten Bridge nicht vertrauenswürdig",
    no_module: "Keine Sensoren gefunden",
    several_bridges: "⚠ Mehr als ein TOWER Bridge Module angeschlossen",
    lost_title: "TOWER Bridge getrennt",
    lost_body: "Seit einer Minute keine Messwerte. Bitte die USB-Verbindung prüfen.",
    remote_lost: "Seit einer Minute keine Messwerte. Die entfernte Bridge ist nicht erreichbar.",
    reconnected_title: "TOWER Bridge wieder verbunden",
    reconnected_body: "Die Messung läuft wieder.",
    test_body: "Benachrichtigungen funktionieren. Sie werden informiert, wenn ein Wert einen Grenzwert überschreitet.",
    update_available: "Update verfügbar: {version}…",
    update_title: "Update verfügbar: {version}",
    update_body: "Eine neue Version von TOWER Bridge steht zum Download bereit.",
    webview2_missing: "Das Dashboard benötigt die Microsoft Edge WebView2 Runtime, die nicht installiert ist.\n\n\
Das Symbol im Infobereich funktioniert weiterhin. WebView2 jetzt herunterladen?",
    download: "Herunterladen",
    cancel: "Abbrechen",
    export_title: "Messwerte exportieren",
    xlsx_sheet: "Messwerte",
    xlsx_time: "Zeit",
    xlsx_time_utc: "Zeit (UTC)",
    xlsx_device: "Gerät",
    xlsx_channel: "I²C-Kanal",
    xlsx_sensor: "Sensor",
    channel_n: "Kanal {n}",
    altitude: "Höhe",
    move_to_applications: "Verschieben Sie TOWER Bridge in den Ordner „Programme“, bevor Sie „Bei Anmeldung öffnen“ aktivieren.",
    login_in_dev_instance: "Eine Entwicklungsinstanz (simuliert oder mit anderem Datenordner) kann nicht bei der Anmeldung starten.",
    cannot_save_settings: "Einstellungen können nicht gespeichert werden: {error}",
    cannot_start: "TOWER Bridge kann nicht starten.\n\n{error}",
    already_running: "Es läuft bereits eine andere Instanz von TOWER Bridge: {holder}. Beenden Sie sie und starten Sie die App erneut.",
    already_running_other: "Es läuft bereits eine andere Instanz von TOWER Bridge mit denselben Daten. Beenden Sie sie und starten Sie die App erneut.",
};

static PL: Tr = Tr {
    metrics: [
        "Temperatura",
        "Wilgotność",
        "Oświetlenie",
        "Ciśnienie",
        "CO₂",
        "VOC",
        "eCO₂",
    ],
    high: [
        "Wysoka temperatura",
        "Wysoka wilgotność",
        "Wysokie natężenie oświetlenia",
        "Wysokie ciśnienie",
        "Wysokie stężenie CO₂",
        "Wysokie stężenie VOC",
        "Wysokie stężenie eCO₂",
    ],
    low: [
        "Niska temperatura",
        "Niska wilgotność",
        "Niskie natężenie oświetlenia",
        "Niskie ciśnienie",
        "Niskie stężenie CO₂",
        "Niskie stężenie VOC",
        "Niskie stężenie eCO₂",
    ],
    back_to_normal: "{metric}: ponownie w normie",
    above_limit: "{value} przekracza limit {limit}.",
    below_limit: "{value} jest poniżej limitu {limit}.",
    within_limits: "{value} ponownie mieści się w zakresie.",
    open_dashboard: "Otwórz pulpit…",
    open_at_login: "Uruchamiaj przy logowaniu",
    mqtt_error: "błąd",
    mqtt_connecting: "łączenie…",
    quit: "Zakończ TOWER Bridge",
    searching: "Wyszukiwanie TOWER Bridge…",
    measuring: "Pomiar…",
    updated: "Zaktualizowano {time}",
    not_connected: "TOWER Bridge nie jest podłączony",
    no_permission: "Brak uprawnień do urządzenia (zobacz Instrukcję)",
    i2c_dev_missing: "Moduł jądra i2c-dev nie jest załadowany (zobacz Instrukcję)",
    busy: "Urządzenie jest używane przez inny program",
    bridge_error: "Błąd urządzenia, ponowne łączenie…",
    remote_unreachable: "Zdalny bridge niedostępny",
    remote_unauthorized: "Zdalny bridge odrzucił token",
    remote_error: "Błąd zdalnego bridge'a",
    remote_own_address: "Adres zdalnego bridge'a to ten komputer",
    remote_untrusted: "Certyfikat zdalnego bridge'a nie jest zaufany",
    no_module: "Nie znaleziono czujników",
    several_bridges: "⚠ Podłączono więcej niż jeden TOWER Bridge Module",
    lost_title: "TOWER Bridge odłączony",
    lost_body: "Brak pomiarów od minuty. Sprawdź połączenie USB.",
    remote_lost: "Brak pomiarów od minuty. Zdalny bridge jest niedostępny.",
    reconnected_title: "TOWER Bridge ponownie podłączony",
    reconnected_body: "Pomiary zostały wznowione.",
    test_body: "Powiadomienia działają. Otrzymasz powiadomienie, gdy wartość przekroczy limit.",
    update_available: "Dostępna aktualizacja: {version}…",
    update_title: "Dostępna aktualizacja: {version}",
    update_body: "Nowa wersja TOWER Bridge jest gotowa do pobrania.",
    webview2_missing: "Pulpit wymaga środowiska Microsoft Edge WebView2 Runtime, które nie jest zainstalowane.\n\n\
Ikona w zasobniku działa dalej. Pobrać WebView2 teraz?",
    download: "Pobierz",
    cancel: "Anuluj",
    export_title: "Eksport pomiarów",
    xlsx_sheet: "Pomiary",
    xlsx_time: "Czas",
    xlsx_time_utc: "Czas (UTC)",
    xlsx_device: "Urządzenie",
    xlsx_channel: "Kanał I²C",
    xlsx_sensor: "Czujnik",
    channel_n: "kanał {n}",
    altitude: "Wysokość",
    move_to_applications: "Przed włączeniem uruchamiania przy logowaniu przenieś TOWER Bridge do folderu Aplikacje.",
    login_in_dev_instance: "Instancja deweloperska (symulowany TOWER Bridge lub inny folder danych) nie może uruchamiać się po zalogowaniu.",
    cannot_save_settings: "Nie można zapisać ustawień: {error}",
    cannot_start: "Nie można uruchomić TOWER Bridge.\n\n{error}",
    already_running: "Działa już inny TOWER Bridge: {holder}. Zakończ go i uruchom aplikację ponownie.",
    already_running_other: "Działa już inny TOWER Bridge z tymi samymi danymi. Zakończ go i uruchom aplikację ponownie.",
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_codes() {
        assert_eq!(Lang::from_code("cs-CZ"), Some(Lang::Cs));
        assert_eq!(Lang::from_code("de_AT"), Some(Lang::De));
        assert_eq!(Lang::from_code("pl"), Some(Lang::Pl));
        assert_eq!(Lang::from_code("fr-FR"), None);
        assert_eq!(Lang::effective(LanguagePref::Sk), Lang::Sk);
    }

    /// Every text of a dictionary, by field (arrays get an index).
    fn texts(tr: &Tr) -> Vec<(String, String)> {
        // The Debug form lists the fields in order: name: "text" or [..].
        let debug = format!("{tr:#?}");
        let mut out = Vec::new();
        let mut field = String::new();
        let mut index = 0;
        for line in debug.lines().map(str::trim) {
            if let Some((name, rest)) = line.split_once(": ") {
                field = name.to_string();
                index = 0;
                if rest.starts_with('"') {
                    out.push((field.clone(), rest.trim_end_matches(',').to_string()));
                }
            } else if line.starts_with('"') {
                out.push((
                    format!("{field}[{index}]"),
                    line.trim_end_matches(',').to_string(),
                ));
                index += 1;
            }
        }
        out
    }

    fn placeholders(text: &str) -> Vec<String> {
        let mut found: Vec<String> = text
            .split('{')
            .skip(1)
            .filter_map(|part| part.split_once('}').map(|(name, _)| name.to_string()))
            .collect();
        found.sort();
        found
    }

    #[test]
    fn every_language_has_every_text_with_the_same_placeholders() {
        let reference = texts(Lang::En.tr());
        assert!(reference.len() > 40, "{} texts", reference.len());
        for lang in [Lang::Cs, Lang::Sk, Lang::De, Lang::Pl] {
            let other = texts(lang.tr());
            assert_eq!(other.len(), reference.len(), "{lang:?}");
            for ((field, en), (f2, text)) in reference.iter().zip(&other) {
                assert_eq!(field, f2);
                assert!(text.len() > 2, "{lang:?} {field} is empty");
                assert_eq!(
                    placeholders(text),
                    placeholders(en),
                    "{lang:?} {field}: {text}"
                );
            }
        }
    }

    #[test]
    fn fill_placeholders() {
        let t = Lang::Cs.tr();
        assert_eq!(
            fill(t.above_limit, &[("value", "30,1 °C"), ("limit", "28,0 °C")]),
            "30,1 °C je nad limitem 28,0 °C."
        );
        assert_eq!(
            fill(t.back_to_normal, &[("metric", t.metric(Metric::Pressure))]),
            "Tlak je opět v normě"
        );
    }
}
