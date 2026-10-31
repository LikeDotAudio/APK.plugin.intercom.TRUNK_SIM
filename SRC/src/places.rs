// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Where a frame is, for saying it (ROAD-3453): country and continent from the
//! caster's retained site documents (`trunk/Site/{slug}`, contracts/TRUNK.md),
//! which replace frame-sim's HTTP GET of `/api/sites`; the airport code and a
//! continent for a site whose document leaves it blank are the Trunk-Caster
//! SDK's own `sites::airport_of` / `continent_of`, copied from
//! PLUGIN.TRUNK_CASTER `src/sdk/sites.rs` unchanged.

use serde_json::Value;
use std::collections::BTreeMap;

/// What a site is, for saying it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub country: String,
    pub continent: String,
}

/// Site name → place, kept from the retained site documents.
#[derive(Debug, Default)]
pub struct Places {
    by_name: BTreeMap<String, Place>,
    by_slug: BTreeMap<String, String>,
}

impl Places {
    /// One retained `trunk/Site/{slug}` document; an empty payload erases it.
    pub fn set(&mut self, slug: &str, payload: &[u8]) {
        if let Some(name) = self.by_slug.remove(slug) {
            self.by_name.remove(&name);
        }
        let Ok(v) = serde_json::from_slice::<Value>(payload) else { return };
        let (Some(name), Some(country)) = (v["name"].as_str(), v["country"].as_str()) else { return };
        let continent = v["continent"].as_str().filter(|c| !c.is_empty()).map(str::to_string).unwrap_or_else(|| continent_of(country).to_string());
        self.by_slug.insert(slug.to_string(), name.to_string());
        self.by_name.insert(name.to_string(), Place { country: country.to_string(), continent });
    }

    /// The place of a site, or a spoken "unknown" when no document named it.
    pub fn of(&self, site: &str) -> Place {
        self.by_name.get(site).cloned().unwrap_or_else(|| Place { country: "unknown country".into(), continent: "unknown continent".into() })
    }

    pub fn len(&self) -> usize {
        self.by_name.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_name.is_empty()
    }
}

/// The continent a country sits on (for the Overlord's grouping).
pub fn continent_of(country: &str) -> &'static str {
    let c = country.to_ascii_lowercase();
    let is = |names: &[&str]| names.iter().any(|n| c.contains(n));
    if is(&["united states", "canada", "mexico", "guatemala", "cuba", "panama", "costa rica", "jamaica"]) {
        "North America"
    } else if is(&["brazil", "argentina", "chile", "colombia", "peru", "venezuela", "uruguay", "bolivia", "ecuador", "paraguay"]) {
        "South America"
    } else if is(&[
        "united kingdom", "ireland", "france", "germany", "spain", "portugal", "italy", "netherlands", "belgium", "switzerland",
        "austria", "denmark", "norway", "sweden", "finland", "poland", "czech", "hungary", "greece", "ukraine", "russia",
        "romania", "croatia", "serbia", "iceland", "luxembourg",
    ]) {
        "Europe"
    } else if is(&["egypt", "kenya", "nigeria", "south africa", "morocco", "ghana", "ethiopia", "tanzania", "algeria", "tunisia"]) {
        "Africa"
    } else if is(&[
        "saudi", "emirates", "israel", "türkiye", "turkey", "qatar", "iran", "iraq", "kuwait", "jordan", "lebanon", "oman",
        "bahrain", "syria", "yemen",
    ]) {
        "Middle East"
    } else if is(&[
        "india", "thailand", "singapore", "malaysia", "indonesia", "philippines", "vietnam",
        "china", "taiwan", "korea", "japan", "pakistan", "bangladesh",
    ]) {
        "Asia"
    } else if is(&["australia", "new zealand", "fiji", "papua"]) {
        "Oceania"
    } else {
        "Other"
    }
}

/// The IATA code of the main airport serving a site (a city, or a state's or
/// province's biggest airport). Unknown sites get the first three letters.
pub fn airport_of(name: &str) -> String {
    const AIRPORTS: &[(&str, &str)] = &[
        ("alabama", "BHM"), ("alaska", "ANC"), ("alberta", "YYC"), ("amman", "AMM"), ("amsterdam", "AMS"), ("ankara", "ESB"),
        ("arizona", "PHX"), ("arkansas", "LIT"), ("athens", "ATH"), ("atlanta", "ATL"), ("auckland", "AKL"), ("baghdad", "BGW"),
        ("bangalore", "BLR"), ("bangkok", "BKK"), ("barcelona", "BCN"), ("bavaria", "MUC"), ("beijing", "PEK"), ("beirut", "BEY"),
        ("berlin", "BER"), ("bern", "BRN"), ("bogot", "BOG"), ("boston", "BOS"), ("bras", "BSB"), ("british columbia", "YVR"),
        ("brussels", "BRU"), ("budapest", "BUD"), ("buenos aires", "EZE"), ("busan", "PUS"), ("cairo", "CAI"), ("california", "LAX"),
        ("canberra", "CBR"), ("cape town", "CPT"), ("casablanca", "CMN"), ("chicago", "ORD"), ("colorado", "DEN"), ("connecticut", "BDL"),
        ("copenhagen", "CPH"), ("dallas", "DFW"), ("delaware", "ILG"), ("denver", "DEN"), ("doha", "DOH"), ("dubai", "DXB"),
        ("dublin", "DUB"), ("florida", "MCO"), ("frankfurt", "FRA"), ("georgia", "ATL"), ("glasgow", "GLA"), ("gothenburg", "GOT"),
        ("guadalajara", "GDL"), ("hamburg", "HAM"), ("hanoi", "HAN"), ("hawaii", "HNL"), ("helsinki", "HEL"), ("hokkaido", "CTS"),
        ("hong kong", "HKG"), ("idaho", "BOI"), ("illinois", "ORD"), ("indiana", "IND"), ("iowa", "DSM"), ("jakarta", "CGK"),
        ("johannesburg", "JNB"), ("kansas", "ICT"), ("karnataka", "BLR"), ("kentucky", "SDF"), ("krak", "KRK"), ("kuala lumpur", "KUL"),
        ("kuwait", "KWI"), ("kyiv", "KBP"), ("lagos", "LOS"), ("lima", "LIM"), ("lisbon", "LIS"), ("london", "LHR"),
        ("los angeles", "LAX"), ("louisiana", "MSY"), ("lyon", "LYS"), ("madrid", "MAD"), ("maharashtra", "BOM"), ("maine", "PWM"),
        ("manama", "BAH"), ("manchester", "MAN"), ("manila", "MNL"), ("manitoba", "YWG"), ("maryland", "BWI"), ("massachusetts", "BOS"),
        ("medell", "MDE"), ("melbourne", "MEL"), ("mexico city", "MEX"), ("miami", "MIA"), ("michigan", "DTW"), ("milan", "MXP"),
        ("minnesota", "MSP"), ("mississippi", "JAN"), ("missouri", "STL"), ("montana", "BZN"), ("montreal", "YUL"), ("moscow", "SVO"),
        ("mumbai", "BOM"), ("munich", "MUC"), ("muscat", "MCT"), ("nairobi", "NBO"), ("nashville", "BNA"), ("nebraska", "OMA"),
        ("nevada", "LAS"), ("new brunswick", "YQM"), ("new delhi", "DEL"), ("new hampshire", "MHT"), ("new jersey", "EWR"),
        ("new mexico", "ABQ"), ("new south wales", "SYD"), ("new york", "JFK"), ("newfoundland", "YYT"), ("north carolina", "CLT"),
        ("north dakota", "FAR"), ("north rhine", "DUS"), ("northern ireland", "BFS"), ("northern territory", "DRW"),
        ("northwest territories", "YZF"), ("nova scotia", "YHZ"), ("nunavut", "YFB"), ("ohio", "CLE"), ("oklahoma", "OKC"),
        ("ontario", "YYZ"), ("oregon", "PDX"), ("osaka", "KIX"), ("oslo", "OSL"), ("ottawa", "YOW"), ("paris", "CDG"),
        ("pennsylvania", "PHL"), ("perth", "PER"), ("porto alegre", "POA"), ("prague", "PRG"), ("prince edward", "YYG"),
        ("quebec", "YQB"), ("queensland", "BNE"), ("rhode island", "PVD"), ("rio de janeiro", "GIG"), ("riyadh", "RUH"),
        ("rome", "FCO"), ("rotterdam", "RTM"), ("san francisco", "SFO"), ("santiago", "SCL"), ("saskatchewan", "YXE"),
        ("scotland", "EDI"), ("seattle", "SEA"), ("seoul", "ICN"), ("shanghai", "PVG"), ("singapore", "SIN"),
        ("south australia", "ADL"), ("south carolina", "CHS"), ("south dakota", "FSD"), ("stockholm", "ARN"), ("sydney", "SYD"),
        ("s\u{e3}o paulo", "GRU"), ("sao paulo", "GRU"), ("taipei", "TPE"), ("tamil nadu", "MAA"), ("tasmania", "HBA"),
        ("tel aviv", "TLV"), ("tennessee", "BNA"), ("texas", "DFW"), ("tokyo", "HND"), ("toronto", "YYZ"), ("utah", "SLC"),
        ("vancouver", "YVR"), ("vermont", "BTV"), ("victoria", "MEL"), ("vienna", "VIE"), ("virginia", "IAD"), ("wales", "CWL"),
        ("warsaw", "WAW"), ("washington state", "SEA"), ("washington", "DCA"), ("wellington", "WLG"), ("west virginia", "CRW"),
        ("western australia", "PER"), ("wisconsin", "MKE"), ("wyoming", "JAC"), ("yukon", "YXY"), ("zurich", "ZRH"),
    ];
    let n = name.to_lowercase();
    // Longest key first, so "washington state" beats "washington" and
    // "west virginia" beats "virginia".
    AIRPORTS
        .iter()
        .filter(|(k, _)| n.starts_with(k))
        .max_by_key(|(k, _)| k.len())
        .map(|(_, code)| code.to_string())
        .unwrap_or_else(|| n.chars().filter(|c| c.is_ascii_alphabetic()).take(3).collect::<String>().to_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_site_document_names_its_place_and_an_empty_one_erases_it() {
        let mut p = Places::default();
        p.set("copenhagen", br#"{"name":"Copenhagen","slug":"copenhagen","country":"Denmark","continent":"","tier":"capital"}"#);
        assert_eq!(p.of("Copenhagen"), Place { country: "Denmark".into(), continent: "Europe".into() });
        p.set("copenhagen", b"");
        assert_eq!(p.of("Copenhagen").country, "unknown country");
        assert!(p.is_empty());
    }

    #[test]
    fn airports_take_the_longest_key() {
        assert_eq!(airport_of("Washington State"), "SEA");
        assert_eq!(airport_of("Washington"), "DCA");
        assert_eq!(airport_of("Copenhagen"), "CPH");
        assert_eq!(airport_of("Xyzzy"), "XYZ");
    }
}
