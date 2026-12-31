//! The mod's settings, which PengVIn shows in its menu and keeps. They are read as the game starts.

use host::config::Config;

pub struct Settings {
    pub map_markers: bool,
    /// How near an interior has to be for its mark on the map, in metres; None: however far.
    pub map_markers_within: Option<f32>,
    pub map_buildings: bool,
    pub people: bool,
    /// How many of every hundred homes are locked.
    pub locked_homes: u32,
    pub full_log: bool,
}

impl Settings {
    pub fn register(config: &Config) -> Self {
        let on = |key, label, about, first| config.register_bool(key, label, about, first, None, 0).map_or(first, |id| config.get_bool(id));
        let number = |key, label, about, first, most, step| {
            config.register_int(key, label, about, first, 0, most, step, None, 0).map_or(first, |id| config.get_int(id).clamp(0, most))
        };
        let next = "Takes effect at the next start. / Gilt ab dem nächsten Start.";
        let within = number("map_markers_within", "Doors on the map within (m) / Türen auf der Karte bis (m)", "0 shows all of them. / 0 zeigt alle.", 0, 5000, 50);
        Self {
            map_markers: on("map_markers", "Doors on the map / Türen auf der Karte", next, true),
            map_markers_within: (within > 0).then_some(within as f32),
            map_buildings: on("map_buildings", "Darker buildings on the map / Gebäude auf der Karte dunkler", next, true),
            people: on("people", "People in the buildings / Bewohner in den Gebäuden", next, true),
            locked_homes: number("locked_homes", "Locked homes (%) / Verschlossene Häuser (%)", "Break in to open them. / Zum Öffnen einbrechen.", 80, 100, 5) as u32,
            full_log: on("full_log", "Detailed log / Ausführliches Log", "Only to look for a fault. / Nur zur Fehlersuche.", false),
        }
    }
}
