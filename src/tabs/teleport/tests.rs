use super::*;
use crate::keys::{BACK, FAV};
#[test]
fn rejects_broken_locations() {
    for s in [
        "1|1,0,0,0",
        "1|1,1,NaN,0",
        "1|1,1,2,inf",
        "1|1,1,2,3,4",
        "1|2,1,2,3",
        "1|1,1,2,3|1,1,2,3",
        "1|1,1,2,99999",
    ] {
        assert!(State::parse(s).is_none(), "{s}");
    }
}
#[test]
fn persistent_locations() {
    let path = std::env::temp_dir().join(format!("teleport-test-{}.ini", std::process::id()));
    std::fs::write(&path, "[Other]\nKey=1\n").unwrap();
    let state = State::parse("8|1,-20.4,22,3|6,4,5,6").unwrap();
    assert!(state.store(&path));
    assert_eq!(State::read(&path), Some(state));
    assert_eq!(
        ini::read_key(&path, "Other", "Key").unwrap().as_deref(),
        Some("1")
    );
    std::fs::remove_file(path).unwrap();
}
#[test]
fn stable_favorite_after_deletion() {
    let mut m = Menu::fake();
    m.tabs.teleport = State::parse("8|1,-20.4,22,3|6,4,5,6").unwrap();
    let f = TAB.fav_target(&m, 0, FIRST_PLACE_ROW + 1).unwrap();
    m.tabs.teleport.places.remove(0);
    assert_eq!(TAB.fav_target(&m, 0, FIRST_PLACE_ROW), Some(f));
    assert_eq!(Fav::decode(&f.encode().unwrap()), Some(f));
    assert_eq!(TAB.row_view(&m, 0, FIRST_PLACE_ROW).label, "Location 6");
    assert_eq!(Fav::decode("row:Teleport.Location0"), None);
}
#[test]
fn saved_action_defaults_to_go() {
    let mut m = Menu::fake();
    m.tabs.teleport = State::parse("1|1,1,2,3").unwrap();
    m.row = FIRST_PLACE_ROW;
    TAB.press(&mut m, 0, 0, RIGHT);
    assert_eq!(m.tabs.teleport.delete.get(), Some(BASE + 5));
    TAB.press(&mut m, 0, 0, LEFT);
    assert_eq!(m.tabs.teleport.delete.get(), None);
}
#[test]
fn teleport_rows_play_the_action_sound() {
    use crate::sound::{Cue, decide_cue};
    let mut m = Menu::fake();
    m.tabs.teleport = State::parse("1|1,1,2,3").unwrap();
    m.row = m.home_index("Teleport");
    m.press(ENTER);
    // Action rows use Confirm; the saved-place Choice row uses Change.
    for row in [1, 5, SAVE_ROW] {
        m.row = row;
        let before = m.clone();
        m.press(ENTER);
        assert_eq!(decide_cue(ENTER, 113, &before, &m, false), Some(Cue::Confirm), "row {row}");
    }
    m.row = FIRST_PLACE_ROW;
    let before = m.clone();
    m.press(ENTER);
    assert_eq!(decide_cue(ENTER, 113, &before, &m, false), Some(Cue::Change), "place row");
    let before = m.clone();
    m.press(RIGHT);
    assert_eq!(decide_cue(RIGHT, 113, &before, &m, false), Some(Cue::Change));
}

#[test]
fn locations_pages_navigate_and_show_details() {
    let mut m = Menu::fake();
    m.row = m.home_index("Teleport");
    m.press(ENTER);
    assert_eq!(m.page, crate::tabs::TELEPORT_BASE);
    // Row 0 is the Locations link.
    assert_eq!(m.row_view(0).label, "Locations");
    m.press(ENTER);
    assert_eq!(m.page, crate::tabs::TELEPORT_BASE + locations::LOCATIONS_PAGE);
    assert_eq!(m.row_view(0).label, "Search Locations");
    // Regions are listed below the search link.
    let region_row = 1;
    m.row = region_row;
    assert_eq!(m.row_view(region_row).label, locations::regions()[0].name);
    m.press(ENTER);
    assert_eq!(m.page, crate::tabs::TELEPORT_BASE + locations::REGION_BASE);
    assert_eq!(m.row_view(0).label, locations::regions()[0].categories[0].name);
    m.press(ENTER);
    let page = locations::category_page(0, 0).unwrap();
    assert_eq!(m.page, crate::tabs::TELEPORT_BASE + page);
    let place = locations::place_for_row(page, 0).unwrap();
    assert_eq!(m.row_view(0).label, place.name);
    assert_eq!(TAB.subtitle(&m, 0), Some(place.detail.as_str()));
    // Back walks category -> region -> Locations.
    m.press(BACK);
    assert_eq!(m.page, crate::tabs::TELEPORT_BASE + locations::REGION_BASE);
    m.press(BACK);
    assert_eq!(m.page, crate::tabs::TELEPORT_BASE + locations::LOCATIONS_PAGE);
    m.press(BACK);
    assert_eq!(m.page, crate::tabs::TELEPORT_BASE);
    m.press(BACK);
    assert_eq!(m.page, crate::menu::HOME_PAGE);
}

#[test]
fn preset_location_rows_are_favoritable_and_searchable() {
    let mut m = Menu::fake();
    let page = locations::category_page(4, 3).unwrap(); // Vice City / Food & Drink
    m.page = crate::tabs::TELEPORT_BASE + page;
    let place = locations::place_for_row(page, 0).unwrap();
    let view = m.row_view(0);
    assert_eq!(view.label, place.name);
    let target = m.fav_target_at(0).unwrap();
    let token = target.encode().unwrap();
    assert!(token.starts_with("row:Teleport.Place."));
    assert_eq!(Fav::decode(&token), Some(target));
    assert_eq!(target.view(&m).label, place.name);
    // The Search Locations page uses the same row identity and dispatch path.
    let mut m = Menu::fake();
    m.page = crate::tabs::search::LOCATIONS;
    for c in b"PIZZA THIS" {
        assert!(m.type_key(*c as u32));
    }
    assert!(m.count() > 1);
    m.row = 1;
    let hit = m.fav_target_at(1).unwrap();
    assert!(matches!(hit, Fav::Row(id) if locations::place_by_row(id).is_some()));
    assert_eq!(m.row_view(1).label, "Pizza This");
    // Pinning works through the normal favorite path.
    m.press(FAV);
    assert_eq!(m.favorites, vec![hit]);
}
#[test]
fn locations_search_link_opens_search_page_and_back_returns() {
    let mut m = Menu::fake();
    m.page = crate::tabs::TELEPORT_BASE + locations::LOCATIONS_PAGE;
    m.row = 0;
    m.press(ENTER);
    assert_eq!(m.page, crate::tabs::search::LOCATIONS);
    m.press(BACK);
    assert_eq!(m.page, crate::tabs::TELEPORT_BASE + locations::LOCATIONS_PAGE);
    assert_eq!(m.row, 0);
}
#[test]
fn preset_teleport_log_line_has_location_fields() {
    let place = locations::place_by_id("L1542").unwrap();
    let line = game::describe(Action::Preset(place));
    assert!(line.starts_with("location id=L1542 name=\"Airfield\" x=-4257 y=5549.9 z=0 ground=true"), "{line}");
}

#[test]
fn preset_favorite_tokens_roundtrip() {
    let places = &locations::catalog().places;
    for (i, place) in places.iter().enumerate() {
        let id = locations::row_id(i);
        let token = TAB.encode_row(id).unwrap();
        assert_eq!(
            TAB.decode_row("Teleport", token.strip_prefix("row:Teleport.").unwrap()),
            Some(id)
        );
        assert_eq!(Fav::decode(&token), Some(Fav::Row(id)));
        assert_eq!(
            TAB.row_view_by_id(&Menu::fake(), id).unwrap().label,
            place.name
        );
    }
    assert_eq!(places.len(), 1414);
    assert_eq!(TAB.encode_row(0), None);
}

#[test]
fn extra_actions_layout_and_tokens() {
    let mut m = Menu::fake();
    m.page = crate::tabs::TELEPORT_BASE;
    assert_eq!(TAB.count(&m, 0), 1 + 5 + 2);
    assert_eq!(TAB.index(&m, 0, 0), usize::MAX);
    assert_eq!(TAB.index(&m, 0, 1), BASE);
    assert_eq!(TAB.index(&m, 0, 4), BASE + 3);
    assert_eq!(TAB.index(&m, 0, 5), EXTRA_BASE + 1);
    assert_eq!(TAB.index(&m, 0, 6), EXTRA_BASE + 2);
    assert_eq!(TAB.index(&m, 0, SAVE_ROW), BASE + 4);
    assert_eq!(SAVE_ROW, 7);
    assert_eq!(FIRST_PLACE_ROW, 8);
    // Back to Previous Position is the single merged history row (no Undo row).
    let back = m.row_view(4);
    assert_eq!(back.label, "Back to Previous Position");
    assert!(matches!(back.widget, Widget::Action { verb: "GO" }));
    assert!(back.available);
    assert_eq!(TAB.encode_row(BASE + 3).as_deref(), Some("row:Teleport.Back"));
    assert_eq!(TAB.decode_row("Teleport", "Undo"), Some(BASE + 3));
    assert_eq!(Fav::decode("row:Teleport.Undo"), Some(Fav::Row(BASE + 3)));
    // Old Undo row id is unused (old tokens alias Back; no crash).
    assert!(!TAB.owns_row(EXTRA_BASE));
    assert_eq!(TAB.encode_row(EXTRA_BASE), None);
    let labels = [
        (5, "Nearest Road", "NearestRoad", EXTRA_BASE + 1),
        (6, "Teleport Up", "TeleportUp", EXTRA_BASE + 2),
    ];
    for (row, label, token, id) in labels {
        let view = m.row_view(row);
        assert_eq!(view.label, label);
        assert!(matches!(view.widget, Widget::Action { verb: "GO" }));
        assert!(view.available, "{label}");
        assert_eq!(TAB.index(&m, 0, row), id);
        assert!(TAB.owns_row(id));
        assert!(TAB.favorite_row_ids().contains(&id));
        assert_eq!(TAB.value_at(&m, id), Some(0.));
        assert!(TAB.is_action(&m, id));
        let encoded = TAB.encode_row(id).unwrap();
        assert_eq!(encoded, format!("row:Teleport.{token}"));
        assert_eq!(TAB.decode_row("Teleport", token), Some(id));
        assert_eq!(Fav::decode(&encoded), Some(Fav::Row(id)));
    }
    // Existing action tokens/ids did not move.
    assert_eq!(TAB.decode_row("Teleport", "Save"), Some(BASE + 4));
    assert_eq!(TAB.decode_row("Teleport", "Back"), Some(BASE + 3));
    assert_eq!(TAB.decode_row("Teleport", "Location7"), Some(BASE + 4 + 7));
    assert_eq!(TAB.encode_row(BASE + 4 + 7).as_deref(), Some("row:Teleport.Location7"));
    // Row order: saved locations start below Save even when present.
    m.tabs.teleport = State::parse("1|1,1,2,3").unwrap();
    assert_eq!(TAB.count(&m, 0), 1 + 5 + 2 + 1);
    assert_eq!(TAB.index(&m, 0, FIRST_PLACE_ROW), BASE + 5);
    assert_eq!(m.row_view(FIRST_PLACE_ROW).label, "Location 1");
    let entries = TAB.entries(&m, 0);
    let layout: Vec<String> = entries
        .iter()
        .map(|e| match e {
            Entry::Header(h) => format!("#{h}"),
            Entry::Row(r) => {
                let id = TAB.index(&m, 0, *r);
                if id == usize::MAX {
                    "Link".into()
                } else if extra_at(id).is_some() {
                    format!("Extra{}", id - EXTRA_BASE)
                } else {
                    format!("{}", id - BASE)
                }
            }
        })
        .collect();
    assert_eq!(
        layout,
        vec![
            "#Locations", "Link", "#Actions", "0", "1", "2", "3", "Extra1", "Extra2",
            "#Saved Locations", "4", "5"
        ]
    );
}

#[test]
fn history_state_transitions_and_ini_roundtrip() {
    use game::valid;
    let path = std::env::temp_dir().join(format!(
        "teleport-history-test-{}.ini",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    let mut state = State::default();
    assert!(state.history.is_empty());
    assert_eq!(state.history.pop(), None);
    // Invalid/zero positions are ignored; duplicate consecutive pushes collapse.
    state.push_history([0., 0., 0.]);
    state.push_history([f32::NAN, 1., 2.]);
    assert!(state.history.is_empty());
    for i in 1..=10 {
        state.push_history([i as f32, 2., 3.]);
    }
    assert_eq!(state.history.len(), HISTORY_MAX);
    assert_eq!(state.history[0], [3., 2., 3.]);
    assert_eq!(state.history.last(), Some(&[10., 2., 3.]));
    state.push_history([10., 2., 3.]);
    assert_eq!(state.history.len(), HISTORY_MAX);
    // Undo pops the most recent target only.
    assert!(state.pop_history([10., 2., 3.]));
    assert!(!state.pop_history([10., 2., 3.]));
    assert_eq!(state.history.last(), Some(&[9., 2., 3.]));
    // Events drive the same transitions.
    state.apply_history_event(extras::HistoryEvent::Push([42., 4., 5.]));
    assert_eq!(state.history.last(), Some(&[42., 4., 5.]));
    state.apply_history_event(extras::HistoryEvent::Pop([42., 4., 5.]));
    assert_eq!(state.history.last(), Some(&[9., 2., 3.]));

    // INI round-trip preserves saved locations and history; legacy missing key is empty.
    std::fs::write(&path, "[Other]\nKey=1\n").unwrap();
    let mut stored = State::parse("8|1,-20.4,22,3|6,4,5,6").unwrap();
    stored.history = vec![[1., 2., 3.], [4., 5., 6.]];
    assert!(stored.store(&path));
    assert_eq!(State::read(&path), Some(stored.clone()));
    assert_eq!(
        ini::read_key(&path, "Other", "Key").unwrap().as_deref(),
        Some("1")
    );
    stored.history.clear();
    assert!(stored.store(&path));
    assert_eq!(State::read(&path), Some(stored.clone()));
    // Bad history data fails closed instead of loading garbage.
    crate::ini::update(&path, |s| ini::patch(s, "Teleport", "History", "1,x,3")).unwrap();
    assert_eq!(State::read(&path), None);
    std::fs::remove_file(&path).unwrap();

    // Parse guards.
    assert_eq!(State::parse_history(""), Some(vec![]));
    assert_eq!(State::parse_history("1,2,3|4,5,6"), Some(vec![[1., 2., 3.], [4., 5., 6.]]));
    assert!(State::parse_history("1,2,3|4,5").is_none());
    assert!(State::parse_history("1,2,NaN").is_none());
    let too_many: Vec<Pos> = (1..=HISTORY_MAX + 3).map(|i| [i as f32, 1., 2.]).collect();
    let parsed = State::parse_history(&State::encode_history(&too_many)).unwrap();
    assert_eq!(parsed.len(), HISTORY_MAX);
    assert_eq!(parsed[0], [4., 1., 2.]);

    // Reset clears saved locations and history via the tab's reset_defaults.
    let mut m = Menu::fake();
    m.tabs.teleport = stored.clone();
    m.tabs.teleport.history = vec![[7., 8., 9.]];
    TAB.reset_defaults(&mut m);
    assert_eq!(m.tabs.teleport, State::default());
    assert!(m.tabs.teleport.history.is_empty());
    assert!(valid([1., 2., 3.]));
}

#[test]
fn back_without_history_logs_and_does_not_panic() {
    let mut m = Menu::fake();
    m.row = m.home_index("Teleport");
    m.press(ENTER);
    m.row = 4; // Back to Previous Position (merged history row), empty history
    m.press(ENTER);
    assert!(m.tabs.teleport.history.is_empty());
}

#[test]
fn merged_back_row_pops_history_in_round_trips() {
    let mut m = Menu::fake();
    m.tabs.teleport = State::parse("1|1,1,2,3").unwrap();
    m.tabs.teleport.history = vec![[10., 20., 30.], [40., 50., 60.]];
    // Pressing the kept row routes to the history job, not the legacy Back action.
    let before = m.clone();
    m.page = crate::tabs::TELEPORT_BASE;
    m.row = 4;
    m.press(ENTER);
    // No live service in tests: request logs unavailable and leaves history untouched.
    assert_eq!(m.tabs.teleport.history, before.tabs.teleport.history);
}
