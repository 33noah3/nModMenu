//! Central UI translation and controller-glyph setting.
//!
//! The menu keeps all English source strings in tabs and services. Translation
//! happens only at the presentation boundary (`ui::scene`, `core::ui::widgets`
//! and `binds` prompts), keyed by the exact English source string. A missing or
//! empty entry therefore falls back to English without affecting logic, search
//! indexes, saved favourites or stored keybind paths.
//!
//! Each language is one TSV data file embedded with `include_str!`:
//! `English source <TAB> translation`. Lines starting with `#` are comments.
//! Empty translations are accepted and behave exactly like missing entries.

use crate::core::tab::{RowView, Widget};
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
#[repr(usize)]
pub enum Language {
    #[default]
    En = 0,
    Ar = 1,
    De = 2,
    Es = 3,
    Fr = 4,
    Id = 5,
    It = 6,
    Ja = 7,
    Ko = 8,
    Pl = 9,
    PtBr = 10,
    Ru = 11,
    Sv = 12,
    Th = 13,
    Tr = 14,
    ZhCn = 15,
    ZhTw = 16,
}

impl Language {
    /// Screenshot order: the order used by the Language setting.
    pub const ALL: [Language; 17] = [
        Self::En,
        Self::Ar,
        Self::De,
        Self::Es,
        Self::Fr,
        Self::Id,
        Self::It,
        Self::Ja,
        Self::Ko,
        Self::Pl,
        Self::PtBr,
        Self::Ru,
        Self::Sv,
        Self::Th,
        Self::Tr,
        Self::ZhCn,
        Self::ZhTw,
    ];

    pub const fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Ar => "ar",
            Self::De => "de",
            Self::Es => "es",
            Self::Fr => "fr",
            Self::Id => "id",
            Self::It => "it",
            Self::Ja => "ja",
            Self::Ko => "ko",
            Self::Pl => "pl",
            Self::PtBr => "pt-BR",
            Self::Ru => "ru",
            Self::Sv => "sv",
            Self::Th => "th",
            Self::Tr => "tr",
            Self::ZhCn => "zh-CN",
            Self::ZhTw => "zh-TW",
        }
    }

    /// Endonym shown in the Language picker. These names are never translated.
    pub const fn native_name(self) -> &'static str {
        match self {
            Self::En => "English",
            Self::Ar => "العربية",
            Self::De => "Deutsch",
            Self::Es => "Español",
            Self::Fr => "Français",
            Self::Id => "Bahasa Indonesia",
            Self::It => "Italiano",
            Self::Ja => "日本語",
            Self::Ko => "한국어",
            Self::Pl => "Polski",
            Self::PtBr => "Português (Brasil)",
            Self::Ru => "Русский",
            Self::Sv => "Svenska",
            Self::Th => "ไทย",
            Self::Tr => "Türkçe",
            Self::ZhCn => "简体中文",
            Self::ZhTw => "繁體中文",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        let normalized = s.trim().to_ascii_lowercase().replace('_', "-");
        Self::ALL.into_iter().find(|lang| {
            let code = lang.code().to_ascii_lowercase();
            normalized == code
                || normalized == lang.native_name().to_ascii_lowercase()
        })
    }

    pub fn step(self, forward: bool) -> Self {
        let i = Self::ALL
            .iter()
            .position(|&l| l == self)
            .unwrap_or_default();
        Self::ALL[(i + if forward { 1 } else { Self::ALL.len() - 1 }) % Self::ALL.len()]
    }

    fn raw(self) -> &'static str {
        match self {
            Self::En => include_str!("en.tsv"),
            Self::Ar => include_str!("ar.tsv"),
            Self::De => include_str!("de.tsv"),
            Self::Es => include_str!("es.tsv"),
            Self::Fr => include_str!("fr.tsv"),
            Self::Id => include_str!("id.tsv"),
            Self::It => include_str!("it.tsv"),
            Self::Ja => include_str!("ja.tsv"),
            Self::Ko => include_str!("ko.tsv"),
            Self::Pl => include_str!("pl.tsv"),
            Self::PtBr => include_str!("pt-BR.tsv"),
            Self::Ru => include_str!("ru.tsv"),
            Self::Sv => include_str!("sv.tsv"),
            Self::Th => include_str!("th.tsv"),
            Self::Tr => include_str!("tr.tsv"),
            Self::ZhCn => include_str!("zh-CN.tsv"),
            Self::ZhTw => include_str!("zh-TW.tsv"),
        }
    }
}

/// Settings > Button Icons. Proper names Xbox/PlayStation stay untranslated;
/// "Auto" is translated like any other UI label by the lookup table.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ButtonIcons {
    #[default]
    Auto,
    Xbox,
    PlayStation,
}

impl ButtonIcons {
    pub const ALL: [ButtonIcons; 3] = [Self::Auto, Self::Xbox, Self::PlayStation];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Xbox => "Xbox",
            Self::PlayStation => "PlayStation",
        }
    }

    pub const fn ini_value(self) -> &'static str {
        self.label()
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "xbox" | "xinput" => Self::Xbox,
            "playstation" | "ps" | "ps4" | "ps5" | "dualsense" | "dualshock" => Self::PlayStation,
            _ => Self::Auto,
        }
    }

    pub fn step(self, forward: bool) -> Self {
        let i = Self::ALL.iter().position(|&v| v == self).unwrap_or_default();
        Self::ALL[(i + if forward { 1 } else { Self::ALL.len() - 1 }) % Self::ALL.len()]
    }

    /// Effective drawing style. Auto follows the connected pad when its brand
    /// was detected, otherwise Xbox.
    pub const fn resolve(self, connected: Option<ConnectedPad>) -> PadStyle {
        match (self, connected) {
            (Self::Xbox, _) => PadStyle::Xbox,
            (Self::PlayStation, _) => PadStyle::PlayStation,
            (Self::Auto, Some(ConnectedPad::PlayStation)) => PadStyle::PlayStation,
            (Self::Auto, _) => PadStyle::Xbox,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConnectedPad {
    Xbox,
    PlayStation,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum PadStyle {
    #[default]
    Xbox,
    PlayStation,
}

impl PadStyle {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Xbox => "Xbox",
            Self::PlayStation => "PlayStation",
        }
    }
}

/// Parses one embedded translation table. Empty translations are legal and
/// mean "fall back to English". Rejects malformed columns and duplicate keys.
pub fn parse_table(raw: &'static str) -> Result<Vec<(&'static str, &'static str)>, String> {
    let mut entries = Vec::new();
    let mut seen: HashMap<&'static str, usize> = HashMap::new();
    for (i, raw_line) in raw.split('\n').enumerate() {
        let line_no = i + 1;
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('\t') else {
            return Err(format!("line {line_no}: missing tab separator"));
        };
        if key.is_empty() {
            return Err(format!("line {line_no}: empty source key"));
        }
        if value.contains('\t') {
            return Err(format!("line {line_no}: more than two columns"));
        }
        if let Some(first) = seen.insert(key, line_no) {
            return Err(format!(
                "line {line_no}: duplicate key {key:?} (first on line {first})"
            ));
        }
        entries.push((key, value));
    }
    Ok(entries)
}

static PARSED: [OnceLock<Result<HashMap<&'static str, &'static str>, String>>; 17] =
    [const { OnceLock::new() }; 17];

fn table(lang: Language) -> Option<&'static HashMap<&'static str, &'static str>> {
    if lang == Language::En {
        return None;
    }
    let cell = &PARSED[lang as usize];
    let parsed = cell.get_or_init(|| {
        parse_table(lang.raw()).map(|entries| entries.into_iter().collect::<HashMap<_, _>>())
    });
    match parsed {
        Ok(map) => Some(map),
        Err(e) => {
            crate::log(format!("i18n: table {} invalid: {e}", lang.code()));
            None
        }
    }
}

fn lookup(lang: Language, source: &str) -> Option<&'static str> {
    table(lang)?
        .get(source)
        .copied()
        .filter(|translation| !translation.is_empty())
}

/// Translates one exact English UI source string. Missing or empty entries
/// fall back to the source text unchanged.
pub fn tr<'a>(lang: Language, source: &'a str) -> &'a str {
    if lang == Language::En {
        return source;
    }
    lookup(lang, source).unwrap_or(source)
}

fn has_translation(lang: Language, source: &str) -> bool {
    lookup(lang, source).is_some()
}

/// Splits trailing numeric suffixes such as `"Dismiss All (3)"`, `"Location 2"`
/// or `"Muzzle 1"` into the base English label and the untouched suffix.
fn split_numeric_suffix(source: &str) -> Option<(&str, &str)> {
    if let Some((base, suffix)) = source.rsplit_once(' ')
        && !suffix.is_empty()
        && suffix.chars().all(|c| c.is_ascii_digit())
    {
        return Some((base, &source[base.len()..]));
    }
    // A count of seconds: "Ready in 12 s".
    if let Some(head) = source.strip_suffix(" s")
        && let Some((base, digits)) = head.rsplit_once(' ')
        && !digits.is_empty()
        && digits.chars().all(|c| c.is_ascii_digit())
    {
        return Some((base, &source[base.len()..]));
    }
    if let Some(open) = source.rfind(" (") {
        let tail = &source[open..];
        if tail.ends_with(')') {
            let digits = &tail[2..tail.len() - 1];
            if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
                return Some((&source[..open], tail));
            }
        }
    }
    None
}

/// Like `tr`, but also localizes labels with a dynamic numeric suffix while
/// preserving the number and punctuation (`Location 3`, `Dismiss All (2)`,
/// `Muzzle 1`). Missing base strings still fall back to English unchanged.
pub fn tr_text(lang: Language, source: &str) -> String {
    if lang == Language::En {
        return source.to_string();
    }
    if let Some(exact) = lookup(lang, source) {
        return exact.to_string();
    }
    if let Some((base, suffix)) = split_numeric_suffix(source)
        && let Some(translated) = lookup(lang, base)
    {
        return format!("{translated}{suffix}");
    }
    if let Some(rest) = source.strip_prefix("Rename ")
        && let Some(translated) = lookup(lang, "Rename")
    {
        return format!("{translated} {rest}");
    }
    source.to_string()
}

/// Translates a display path such as `Player / Health / Invincible`, or an
/// already-translated sentence that happens to contain ` / `. Whole-string
/// entries win so search hints are never split into path segments.
pub fn tr_path(lang: Language, source: &str) -> String {
    if lang == Language::En {
        return source.to_string();
    }
    if let Some(exact) = lookup(lang, source) {
        return exact.to_string();
    }
    if source.contains(" / ") {
        return source
            .split(" / ")
            .map(|part| tr_path(lang, part))
            .collect::<Vec<_>>()
            .join(" / ");
    }
    // Place details are "District - flag, flag"; the district name is proper
    // data (English), while the flag words are translated status labels.
    if let Some((head, tail)) = source.rsplit_once(" - ")
        && tail.split(", ").any(|part| lookup(lang, part).is_some())
    {
        let tail = tail
            .split(", ")
            .map(|part| tr_text(lang, part))
            .collect::<Vec<_>>()
            .join(", ");
        return format!("{} - {tail}", tr_path(lang, head));
    }
    if source.contains(", ") {
        return source
            .split(", ")
            .map(|part| tr_text(lang, part))
            .collect::<Vec<_>>()
            .join(", ");
    }
    source.to_string()
}

/// True when at least one path segment or the whole string has an entry.
/// Used by the untranslated report to keep the distinction visible.
pub fn path_is_translated(lang: Language, source: &str) -> bool {
    has_translation(lang, source)
        || source
            .split(" / ")
            .any(|part| has_translation(lang, part))
}

/// Translates every UI-facing text field of a RowView at the presentation
/// boundary, leaving the tab's source data untouched for favourites/search.
pub fn translate_row_view(lang: Language, view: &mut RowView) {
    view.label = match view.i18n_key {
        Some(crate::tabs::spawner::MODEL_KEY) => std::mem::take(&mut view.label),
        Some(key) => lookup(lang, key).map(str::to_string).unwrap_or_else(|| tr_text(lang, &view.label)),
        None => tr_text(lang, &view.label),
    };
    match &mut view.widget {
        Widget::Action { verb } => {
            // `tr` returns the original &'static source when no table entry exists.
            *verb = tr(lang, verb);
        }
        Widget::Choice { text }
        | Widget::Slider { text, .. }
        | Widget::Setting { text, .. } => {
            *text = tr_text(lang, text);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::tab::Widget;

    #[test]
    fn translations_have_intact_characters() {
        for lang in Language::ALL {
            for (key, value) in parse_table(lang.raw()).unwrap() {
                let questions = |s: &str| s.matches(['?', '？', '؟']).count();
                // A Latin-1 lead byte followed by a misread UTF-8 continuation.
                let mojibake = value.chars().zip(value.chars().skip(1)).any(|(a, b)| {
                    matches!(a, 'Ã' | 'Â') && ('\u{80}'..='\u{bf}').contains(&b)
                });
                assert!(
                    !value.trim().is_empty()
                        && questions(value) <= questions(key)
                        && !value.chars().any(char::is_control)
                        && !mojibake
                        && !["\u{fffd}", "\u{feff}", "\u{200b}", "â€", "ðŸ", "ï»¿"]
                            .iter()
                            .any(|bad| value.contains(bad)),
                    "{} {key:?}: {value:?}",
                    lang.code()
                );
            }
        }
    }

    #[test]
    fn every_table_parses_and_has_no_duplicate_keys() {
        for lang in Language::ALL {
            let entries = parse_table(lang.raw())
                .unwrap_or_else(|e| panic!("{} table: {e}", lang.code()));
            if lang == Language::En {
                assert!(entries.is_empty(), "English table should stay empty");
            } else {
                assert!(!entries.is_empty(), "{} table is empty", lang.code());
            }
            let mut keys = std::collections::HashSet::new();
            for (key, _) in entries {
                assert!(keys.insert(key), "{} duplicate {key:?}", lang.code());
                assert!(!key.trim().is_empty(), "{} empty key", lang.code());
                assert!(
                    !key.contains('\t') && !key.contains('\n') && !key.contains('\r'),
                    "{} invalid key {key:?}",
                    lang.code()
                );
            }
        }
    }

    #[test]
    fn table_parser_rejects_malformed_and_duplicate_lines() {
        assert!(parse_table("A\tB").is_ok());
        assert!(parse_table("# comment\n\nA\tB\r\n").is_ok());
        assert!(parse_table("A\t").is_ok(), "empty translation is accepted");
        assert!(parse_table("A").is_err());
        assert!(parse_table("\tB").is_err());
        assert!(parse_table("A\tB\tC").is_err());
        assert!(parse_table("A\tB\nA\tC").is_err());
    }

    #[test]
    fn missing_and_empty_translations_fall_back_to_english() {
        for lang in Language::ALL {
            let source = "__untranslated_source_string__";
            assert_eq!(tr(lang, source), source);
        }
        let raw = "A\tB\nEmpty\t\n";
        let map: HashMap<&str, &str> = parse_table(raw).unwrap().into_iter().collect();
        assert_eq!(map.get("A").copied().filter(|v| !v.is_empty()), Some("B"));
        assert_eq!(map.get("Empty").copied().filter(|v| !v.is_empty()), None);
        assert_eq!(map.get("Missing").copied(), None);
    }

    #[test]
    fn language_codes_names_and_order_match_the_picker() {
        let expected = [
            ("en", "English"),
            ("ar", "العربية"),
            ("de", "Deutsch"),
            ("es", "Español"),
            ("fr", "Français"),
            ("id", "Bahasa Indonesia"),
            ("it", "Italiano"),
            ("ja", "日本語"),
            ("ko", "한국어"),
            ("pl", "Polski"),
            ("pt-BR", "Português (Brasil)"),
            ("ru", "Русский"),
            ("sv", "Svenska"),
            ("th", "ไทย"),
            ("tr", "Türkçe"),
            ("zh-CN", "简体中文"),
            ("zh-TW", "繁體中文"),
        ];
        assert_eq!(Language::ALL.len(), 17);
        for (lang, (code, name)) in Language::ALL.into_iter().zip(expected) {
            assert_eq!(lang.code(), code);
            assert_eq!(lang.native_name(), name);
            assert_eq!(Language::parse(code), Some(lang));
            assert_eq!(Language::parse(&code.to_uppercase()), Some(lang));
        }
        assert_eq!(Language::parse("pt_br"), Some(Language::PtBr));
        assert_eq!(Language::parse("bogus"), None);
        // Cycling through every language returns to the default.
        let mut cur = Language::En;
        for _ in 0..17 {
            cur = cur.step(true);
        }
        assert_eq!(cur, Language::En);
        cur = cur.step(false);
        assert_eq!(cur, Language::ZhTw);
    }

    #[test]
    fn nearby_npcs_label_is_translated_in_every_language() {
        assert_eq!(tr(Language::En, "Nearby NPCs"), "Nearby NPCs");
        for lang in Language::ALL.into_iter().filter(|l| *l != Language::En) {
            assert!(
                lookup(lang, "Nearby NPCs").is_some(),
                "{} misses Nearby NPCs",
                lang.code()
            );
            assert_eq!(
                lookup(lang, "Include Nearby NPCs"),
                None,
                "{} kept the old Include Nearby NPCs key",
                lang.code()
            );
        }
        assert_eq!(
            tr(Language::De, "Nearby NPCs"),
            "NPCs in der N\u{e4}he"
        );
    }

    #[test]
    fn invincible_engine_label_is_translated_in_every_language() {
        for lang in Language::ALL.into_iter().filter(|l| *l != Language::En) {
            assert!(lookup(lang, "Invincible Engine").is_some(), "{} misses Invincible Engine", lang.code());
        }
        assert_eq!(tr(Language::De, "Invincible Engine"), "Unzerst\u{f6}rbarer Motor");
    }

    #[test]
    fn settings_translate_centrally_by_english_source() {
        let mut view = RowView::new(
            "Menu Scale",
            Widget::Choice {
                text: "Standard".into(),
            },
            true,
        );
        translate_row_view(Language::De, &mut view);
        assert_eq!(view.label, "Menügröße");
        match view.widget {
            Widget::Choice { text } => assert_eq!(text, "Standard"),
            _ => panic!("choice expected"),
        }
        let mut action = RowView::new("Reset to Defaults", Widget::Action { verb: "Reset everything" }, true);
        translate_row_view(Language::De, &mut action);
        assert_eq!(action.label, "Auf Standard zurücksetzen");
        assert!(matches!(action.widget, Widget::Action { verb } if verb == "Alles zurücksetzen"));
    }

    #[test]
    fn paths_translate_per_segment() {
        assert_eq!(
            tr_path(Language::De, "Player / Health / Invincible"),
            "Spieler / Gesundheit / Unverwundbar"
        );
        assert_eq!(tr_path(Language::En, "Player / Health"), "Player / Health");
    }

    #[test]
    fn dynamic_numeric_labels_keep_number_and_translate_base() {
        assert_eq!(tr_text(Language::De, "Location 3"), "Ort 3");
        assert_eq!(tr_text(Language::Ja, "Dismiss All (2)"), "すべて解散 (2)");
        assert_eq!(tr_text(Language::De, "Muzzle 1"), "Mündung 1");
        assert_eq!(tr_text(Language::De, "Ready in 12 s"), "Bereit in 12 s");
        assert_eq!(tr_text(Language::En, "Ready in 12 s"), "Ready in 12 s");
        assert_eq!(tr_text(Language::En, "Location 3"), "Location 3");
        assert_eq!(tr_text(Language::De, "New feature 7"), "New feature 7");
        assert_eq!(tr_text(Language::De, "Rename Preset 1"), "Umbenennen Preset 1");
        let mut muscle = RowView::new("Muscle", Widget::Plain, true)
            .with_i18n_key("Body / Muscle");
        translate_row_view(Language::De, &mut muscle);
        assert_eq!(muscle.label, "Muskeln");
        // Other "Muscle" usages (vehicle class) keep their own translation.
        assert_eq!(tr(Language::De, "Muscle"), "Muscle-Cars");
    }

    #[test]
    fn merged_feature_strings_are_translated_and_flags_keep_place_names() {
        for key in [
            "Presets", "Manage", "Save Current Settings", "Delete All Presets",
            "No presets saved yet", "Load", "Overwrite", "Delete", "Rename",
            "Locations", "Search Locations", "Actions", "Regions",
            "Counties & Wilderness", "Keys & Islands", "Towns", "Businesses & Other",
            "Nature & Landmarks", "Animations", "Dances", "Emotes", "Gestures",
            "Sit & Lie", "Fitness", "Work", "Sports & Tricks", "Misc", "Playback",
            "Controls", "Stop Animation", "Loop", "Upper Body Only", "Play", "Playing",
            "ESP", "ESP Mode", "ESP Range", "Box Style", "Box Proportions", "Labels",
            "Colour Theme", "People", "All", "Corners", "Full Box", "Glow Corners",
            "Natural", "Slim", "Tall", "Basic", "Detailed", "Tactical", "Soft",
            "High Contrast", "Weapons Anywhere", "Chest Physics", "Butt Physics",
            "Low", "High", "Max", "closed", "enterable", "unconfirmed",
            "under-construction", "25 m", "50 m", "100 m", "200 m", "300 m", "500 m",
            "Apply Physique", "Restore Physique", "Restore", "Weight", "Stop When Moving",
            "Cancel full-body animation when you move", "Saved in game; updates after sleep",
            "Writes to save; visible after sleep/reload",
            "Writes back first values from this session",
            "Press again to apply (writes to save)", "Body / Muscle",
            "Colour", "Health Bar", "Range", "Show", "People & Vehicles", "Name & Distance",
            "Hip Hop", "Latin", "Rock", "Techno & EDM", "Club & Groove", "Twerk & Pole",
            "Cheers & Social", "Food, Drink & Smoke", "Phone & Camera", "Moods & Idles",
            "Insults & Aggro", "Nods & Head", "Waves & Greetings", "Shrugs & Expressive",
            "Police", "Sitting", "Lying & Beach", "Leaning", "Kneel & Squat",
            "Bodyweight & Warmup", "Free Weights", "Gym Machines & Bars", "Cleaning",
            "Construction & Repair", "Lawn & Garden", "Food & Retail", "Security & Guard",
            "Flips", "Dives", "Reading & Tech", "Street & Errands", "Water & Wash",
            "Bodyweight, free weights & gym machines",
            "Chairs, benches, beach, leaning & kneeling",
            "Cheers, drinks, smoke, phone, moods & idles",
            "Cleaning, construction, lawn, retail & guard",
            "Insults, nods, waves, shrugs & police",
            "Hip Hop, Latin, Rock, Techno, Club & Twerk",
            "Sports, flips & acrobatic dives",
            "Reading, tech, errands & water",
        ] {
            for lang in Language::ALL.into_iter().filter(|l| *l != Language::En) {
                assert!(
                    lookup(lang, key).is_some(),
                    "{} misses {key:?}",
                    lang.code()
                );
            }
        }
        assert_eq!(
            tr_path(Language::De, "Kelly County - unconfirmed"),
            "Kelly County - unbestätigt"
        );
        // Proper place names stay English inside the translated detail line.
        assert!(tr_path(Language::De, "Vice Beach - closed").starts_with("Vice Beach - "));
    }

    fn collect_ui_strings() -> std::collections::BTreeSet<String> {
        use crate::core::tab::{Entry, Widget};
        use std::collections::BTreeSet;
        let mut out = BTreeSet::new();
        let add_widget = |w: &Widget, out: &mut BTreeSet<String>| match w {
            Widget::Action { verb } => {
                out.insert((*verb).to_string());
            }
            Widget::Choice { text }
            | Widget::Slider { text, .. }
            | Widget::Setting { text, .. } => {
                out.insert(text.clone());
            }
            _ => {}
        };
        for fixed in [
            "Mods", "Browse", "Menu", "Find anything", "On", "Off", "Not Available",
            "No image", "CLOSE", "OPEN", "BACK", "FAV", "UNFAV", "SET KEYBIND",
            "REMOVE", "REBIND", "Press a key...",
            "No keybinds yet. Press X (K) on any row to add one.",
            "Press key… (Esc = Cancel)", "Press combo… (B = Cancel)",
            "Hold LB/RB/LT/RT + button",
            "Already used by Menu Open. Esc = Cancel",
            "Already used by Menu Open. B = Cancel",
            "Press again to reset everything", "Reset everything",
            "Presets", "Manage", "Save Current Settings", "Save", "Delete All Presets",
            "Delete all", "Press again to delete", "No presets saved yet", "Load",
            "Overwrite", "Delete", "Rename", "Playing", "Low", "High", "Max",
            "closed", "enterable", "unconfirmed", "under-construction",
            "25 m", "50 m", "100 m", "200 m", "300 m", "500 m",
            "Corners", "Full Box", "Glow Corners", "Natural", "Slim", "Tall",
            "Basic", "Detailed", "Tactical", "Soft", "High Contrast",
            "Body Shape", "New update available",
        ] {
            out.insert(fixed.to_string());
        }
        let mut m = crate::menu::Menu::fake();
        crate::tabs::init_menu(&mut m);
        for row in 0..m.home_count() {
            out.insert(m.home_name(row).to_string());
            let view = m.row_view(row);
            out.insert(view.label.clone());
            add_widget(&view.widget, &mut out);
        }
        for (ti, tab) in crate::tabs::TABS.iter().enumerate() {
            for (local, page) in tab.pages().iter().enumerate() {
                let generated_page = tab.id() == "player"
                    && local >= crate::tabs::player::FIRST_MODEL
                    && crate::tabs::player::model_changer::i18n_generated_page(
                        local - crate::tabs::player::FIRST_MODEL,
                    );
                if !generated_page {
                    out.insert(page.name.to_string());
                }
                m.page = crate::tabs::global_page(ti, local);
                m.row = 0;
                m.top = 0;
                for entry in tab.entries(&m, local) {
                    if let Entry::Header(h) = entry {
                        out.insert(h.to_string());
                    }
                }
                let count = tab.count(&m, local).min(2500);
                for row in 0..count {
                    let view = tab.row_view(&m, local, row);
                    // Model names and alphabetical spans are game data, like vehicle names.
                    let model_label = tab.id() == "spawner"
                        && crate::tabs::spawner::model_label(local, row);
                    let model_changer_data = tab.id() == "player"
                        && local >= crate::tabs::player::FIRST_MODEL
                        && !crate::tabs::player::model_changer::i18n_static_row(
                            local - crate::tabs::player::FIRST_MODEL,
                            row,
                        );
                    if !view.label.is_empty() && !model_label && !model_changer_data {
                        out.insert(view.label.clone());
                    }
                    add_widget(&view.widget, &mut out);
                    if let Some(sub) = tab.subtitle(&m, row) {
                        out.insert(sub.to_string());
                    }
                    if let Some(card) = tab.preview_card(&m) {
                        out.insert(card.title.to_string());
                        out.insert(card.subtitle.to_string());
                        out.insert(card.action.to_string());
                    }
                    if let Some(panel) = tab.build_preview(&m) {
                        out.insert(panel.title.to_string());
                        out.insert(panel.subtitle.to_string());
                        for s in &panel.slots {
                            out.insert(s.slot.clone());
                            out.insert(s.value.clone());
                        }
                        if let Some(over) = &panel.overflow {
                            out.insert(over.clone());
                        }
                    }
                }
            }
        }
        out
    }

    fn report_source_strings() -> Vec<String> {
        use std::collections::BTreeSet;
        let mut proper = BTreeSet::new();
        // Weapon/component proper names from the weapon catalogue.
        for w in crate::weapons::data::WEAPONS {
            proper.insert(w.name.to_string());
        }
        for c in crate::weapons::data::COMPONENTS {
            proper.insert(c.name.to_string());
        }
        // Vehicle display names from the generated catalogue.
        for line in include_str!("../tabs/vehicles/catalog.in").lines() {
            let quoted: Vec<&str> = line.split('"').collect();
            if quoted.len() >= 4 {
                proper.insert(quoted[3].to_string());
            }
        }
        // Clothing item display names (generated tables): only item names are
        // proper names; category/sub-page names stay in the report.
        for line in include_str!("../tabs/player/clothing_data.rs").lines() {
            let Some((_, rest)) = line.split_once("name: \"") else { continue };
            if let Some((name, _)) = rest.split_once('"') {
                proper.insert(name.to_string());
            }
        }
        for line in include_str!("../tabs/player/clothing_names.rs").lines() {
            let quoted: Vec<&str> = line.split('"').collect();
            if line.trim_start().starts_with("(0x") && quoted.len() >= 2 {
                proper.insert(quoted[1].to_string());
            }
        }
        // Animation clip names stay English (proper/data); category headers,
        // subcategory names and subtitles are translated and remain in the report.
        for line in include_str!("../tabs/animations/catalog.txt").lines() {
            if line.starts_with('#') || line.trim().is_empty() {
                continue;
            }
            let fields: Vec<&str> = line.split('|').collect();
            if fields.len() >= 3 {
                proper.insert(fields[2].trim().to_string());
            }
        }
        // Ped scenario item names stay English (proper/data); Scenarios page,
        // controls, and group names are translated and remain in the report.
        for line in include_str!("../tabs/animations/scenarios_catalog.txt").lines() {
            if line.starts_with('#') || line.trim().is_empty() {
                continue;
            }
            let fields: Vec<&str> = line.split('|').collect();
            if fields.len() >= 2 {
                proper.insert(fields[1].trim().to_string());
            }
        }
        // Mission titles are the game's own proper names.
        proper.extend(crate::tabs::world::missions::titles().map(str::to_string));
        // Teleport place names/districts are proper data; region/category
        // headers and status flag words remain translateable.
        for place in &crate::tabs::teleport::locations::catalog().places {
            proper.insert(place.name.to_string());
            proper.insert(place.district.to_string());
        }
        collect_ui_strings()
            .into_iter()
            .filter(|s| !proper.contains(s))
            .filter(|s| !s.contains('\u{FFFD}'))
            .filter(|s| s.chars().any(|c| c.is_alphabetic()))
            .filter(|s| {
                // Numeric readouts and dynamic value templates are not UI wording.
                // (ESP ranges like "25 m" are in the table and checked separately
                // via the fixed list in collect_ui_strings.)
                !(s.starts_with('+')
                    || s.chars().next().is_some_and(|c| c.is_ascii_digit())
                    || s.ends_with(" m/s")
                    || s.ends_with(" m")
                    || s.contains("  ·  ")
                    || s.contains("  •  "))
            })
            .filter(|s| {
                // Native language names are intentionally shown in their own name.
                !Language::ALL.iter().any(|l| l.native_name() == s)
            })
            .filter(|s| {
                // Key names (F2, Enter, Backspace...), short values and the
                // status-bar counter are not menu wording.
                !matches!(
                    s.as_str(),
                    "F2" | "Enter" | "Backspace" | "Esc" | "Delete" | "K" | "F" | "B"
                        | "RB+R" | "RB+L" | "LB+RB" | "LS+RS" | "Space"
                )
            })
            .collect()
    }

    #[test]
    fn untranslated_strings_report_per_language() {
        let strings = report_source_strings();
        let mut out = String::from(
            "# Translation coverage report\n\n\
             Generated from the live UI string collection (proper names, numeric readouts,\n\
             dynamic value templates and native language names excluded). This test fails\n\
             while any language has untranslated UI wording outside the proper-name\n\
             allowlist, so new features cannot ship without translations silently.\n\n",
        );
        let mut failures = Vec::new();
        for lang in Language::ALL.into_iter().filter(|l| *l != Language::En) {
            let missing: Vec<&String> = strings
                .iter()
                .filter(|s| {
                    let numeric_base = split_numeric_suffix(s)
                        .is_some_and(|(base, _)| lookup(lang, base).is_some());
                    let rename_prefix = s.strip_prefix("Rename ").is_some()
                        && lookup(lang, "Rename").is_some();
                    let detail_flags = s
                        .rsplit_once(" - ")
                        .is_some_and(|(_, tail)| {
                            path_is_translated(lang, tail)
                                || tail.split(", ").any(|part| lookup(lang, part).is_some())
                        });
                    lookup(lang, s).is_none()
                        && !path_is_translated(lang, s)
                        && !numeric_base
                        && !rename_prefix
                        && !detail_flags
                })
                .collect();
            out.push_str(&format!(
                "## {} ({}) — {} untranslated of {} UI strings\n\n",
                lang.code(),
                lang.native_name(),
                missing.len(),
                strings.len()
            ));
            if missing.is_empty() {
                out.push_str("None.\n\n");
            } else {
                for s in &missing {
                    out.push_str(&format!("- `{s}`\n"));
                }
                out.push('\n');
                failures.push(format!("{}: {missing:?}", lang.code()));
            }
            // The report must mention every selectable language.
            assert!(out.contains(lang.code()));
        }
        emit_report(&out);
        assert!(
            failures.is_empty(),
            "untranslated UI strings (add all 17-language table rows):\n{}",
            failures.join("\n")
        );
    }

    fn emit_report(report: &str) {
        if let Ok(dir) = std::env::current_dir() {
            let target = dir.join("target-i18n");
            if target.is_dir() {
                let _ = std::fs::write(target.join("i18n-report.md"), report);
            }
        }
    }

    #[test]
    fn button_icon_setting_round_trips_and_resolves_auto() {
        for setting in ButtonIcons::ALL {
            assert_eq!(ButtonIcons::parse(setting.ini_value()), setting);
        }
        assert_eq!(ButtonIcons::parse("ps5"), ButtonIcons::PlayStation);
        assert_eq!(ButtonIcons::parse("bogus"), ButtonIcons::Auto);
        assert_eq!(ButtonIcons::Auto.resolve(None), PadStyle::Xbox);
        assert_eq!(
            ButtonIcons::Auto.resolve(Some(ConnectedPad::Xbox)),
            PadStyle::Xbox
        );
        assert_eq!(
            ButtonIcons::Auto.resolve(Some(ConnectedPad::PlayStation)),
            PadStyle::PlayStation
        );
        assert_eq!(ButtonIcons::Xbox.resolve(Some(ConnectedPad::PlayStation)), PadStyle::Xbox);
        assert_eq!(ButtonIcons::PlayStation.resolve(None), PadStyle::PlayStation);
        let mut cur = ButtonIcons::Auto;
        cur = cur.step(true);
        assert_eq!(cur, ButtonIcons::Xbox);
        cur = cur.step(true);
        assert_eq!(cur, ButtonIcons::PlayStation);
        cur = cur.step(false);
        assert_eq!(cur, ButtonIcons::Xbox);
    }
}
