use super::*;
use crate::{
    keys::{BACK, DOWN, ENTER, FAV, RIGHT},
    menu::{Fav, Menu},
    tabs,
};
use std::collections::HashSet;
use std::mem::{offset_of, size_of};
use std::time::Duration;

#[test]
fn joaat_matches_verified_game_hashes() {
    assert_eq!(catalog::joaat("pickup_ped1"), 0xECE9_6A9C);
    assert_eq!(catalog::joaat("pickup_ped2"), 0x0109_92C8);
    assert_eq!(
        catalog::joaat("gameplay@interaction_ped@carry_fem@dead@pickup_body_sml"),
        0x0003_55DF
    );
    assert_eq!(catalog::joaat("INPUT_MOVE_LR"), 0x4D8F_B4C1);
    assert_eq!(catalog::joaat("INPUT_MOVE_UD"), 0xFDA8_3190);
    assert_eq!(catalog::joaat("INPUT_SPRINT"), 0x8FFC_75D6);
    assert_eq!(catalog::joaat("INPUT_JUMP"), 0xD9D0_E1C0);
    assert_eq!(catalog::joaat("INPUT_ENTER"), 0xCEFD_9220);
    assert_eq!(catalog::joaat("BASE"), catalog::joaat("base"));
}

#[test]
fn embedded_catalog_is_valid_grouped_into_non_empty_subcategories_and_duplicate_free() {
    let cat = catalog::catalog();
    assert!(cat.entries.len() >= 200, "expected rich catalog, got {}", cat.entries.len());
    assert_eq!(cat.by_category.len(), CATEGORIES.len());
    assert_eq!(cat.by_subcategory.len(), SUBCATEGORY_COUNT);
    assert_eq!(PAGES.len(), PAGE_COUNT);

    // Every PageDef for a subcategory matches SUBCATEGORIES in exact order.
    for (si, def) in SUBCATEGORIES.iter().enumerate() {
        let page_def = &PAGES[LOCAL_SUB_BASE + si];
        assert_eq!(page_def.name, def.name);
        assert_eq!(page_def.heading, def.heading);
    }

    let mut labels = HashSet::new();
    let mut pairs = HashSet::new();
    let mut seen_entry_indices = HashSet::new();

    for (ci, subs) in cat.subs_in_category.iter().enumerate() {
        assert!(!subs.is_empty(), "category {} has no subcategories", CATEGORIES[ci]);
        let mut cat_sum = 0usize;
        for &si in subs {
            assert_eq!(SUBCATEGORIES[si].category, ci);
            let bucket = cat.entries_in_sub(si);
            assert!(
                bucket.len() >= 2,
                "subcategory {} / {} should have >= 2 clips, got {}",
                CATEGORIES[ci],
                SUBCATEGORIES[si].name,
                bucket.len()
            );
            cat_sum += bucket.len();
            for &idx in bucket {
                assert!(
                    seen_entry_indices.insert(idx),
                    "entry {idx} appeared in more than one subcategory"
                );
                let e = &cat.entries[idx];
                assert_eq!(e.category, ci);
                assert_eq!(e.subcategory, si);
                assert!(!e.label.is_empty());
                assert!(!e.dict.is_empty());
                assert!(!e.clip.is_empty());
                assert_ne!(e.dict_hash, 0);
                assert_ne!(e.clip_hash, 0);
                assert_eq!(e.dict_hash, catalog::joaat(&e.dict));
                assert_eq!(e.clip_hash, catalog::joaat(&e.clip));
                assert!(
                    labels.insert(e.label.to_ascii_lowercase()),
                    "duplicate label: {}",
                    e.label
                );
                assert!(
                    pairs.insert((e.dict.to_ascii_lowercase(), e.clip.to_ascii_lowercase())),
                    "duplicate pair: {} / {}",
                    e.dict,
                    e.clip
                );
            }
        }
        assert_eq!(cat_sum, cat.entries_in(ci).len());
    }
    // Every clip in the catalog belongs to exactly one subcategory.
    assert_eq!(seen_entry_indices.len(), cat.entries.len());
}

#[test]
fn catalog_parser_rejects_duplicates_malformed_and_empty_subcategories() {
    let base_valid = SUBCATEGORIES
        .iter()
        .enumerate()
        .map(|(i, sub)| {
            format!(
                "{} | {} | Item {i} | dict_{i} | clip_{i} | loop",
                CATEGORIES[sub.category], sub.name
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let parsed = catalog::parse_catalog(&base_valid).expect("all-subcategories fixture should parse");
    assert_eq!(parsed.entries.len(), SUBCATEGORY_COUNT);

    // Duplicate label
    let dup_label = format!("{base_valid}\nDances | Hip Hop | Item 0 | dict_new | clip_new | loop");
    assert!(catalog::parse_catalog(&dup_label).unwrap_err().contains("duplicate label"));

    // Duplicate (dict, clip)
    let dup_pair = format!("{base_valid}\nDances | Hip Hop | Unique Name | dict_0 | clip_0 | loop");
    assert!(catalog::parse_catalog(&dup_pair).unwrap_err().contains("duplicate (dict, clip)"));

    // Unknown category
    let bad_cat = format!("{base_valid}\nNotACategory | Hip Hop | Foo | d | c | loop");
    assert!(catalog::parse_catalog(&bad_cat).unwrap_err().contains("unknown category"));

    // Unknown subcategory for category
    let bad_sub = format!("{base_valid}\nDances | Police | Foo | d | c | loop");
    assert!(catalog::parse_catalog(&bad_sub).unwrap_err().contains("unknown subcategory"));

    // Unknown flag
    let bad_flag = format!("{base_valid}\nDances | Hip Hop | Foo | d | c | bogus");
    assert!(catalog::parse_catalog(&bad_flag).unwrap_err().contains("unknown anim flag"));

    // Malformed column count
    let bad_cols = format!("{base_valid}\nDances | Hip Hop | Missing | Fields");
    assert!(catalog::parse_catalog(&bad_cols).unwrap_err().contains("expected 6"));

    // Empty subcategory
    let empty_sub = "Dances | Hip Hop | Only Dance | dict_d | clip_d | loop\n";
    assert!(catalog::parse_catalog(empty_sub).unwrap_err().contains("is empty"));
}

#[test]
fn scripted_anim_args_matches_game_abi_layout() {
    use game::ScriptedAnimArgs;
    assert_eq!(size_of::<ScriptedAnimArgs>(), 0x90);
    assert_eq!(offset_of!(ScriptedAnimArgs, header), 0x00);
    assert_eq!(offset_of!(ScriptedAnimArgs, dict_hash), 0x08);
    assert_eq!(offset_of!(ScriptedAnimArgs, clip_hash), 0x0C);
    assert_eq!(offset_of!(ScriptedAnimArgs, phase), 0x10);
    assert_eq!(offset_of!(ScriptedAnimArgs, rate), 0x14);
    assert_eq!(offset_of!(ScriptedAnimArgs, weight), 0x18);
    assert_eq!(offset_of!(ScriptedAnimArgs, filter_hash), 0x1C);
    assert_eq!(offset_of!(ScriptedAnimArgs, blend_in_delta), 0x20);
    assert_eq!(offset_of!(ScriptedAnimArgs, blend_out_delta), 0x24);
    assert_eq!(offset_of!(ScriptedAnimArgs, duration_ms), 0x28);
    assert_eq!(offset_of!(ScriptedAnimArgs, extra_flags), 0x34);
    assert_eq!(offset_of!(ScriptedAnimArgs, anim_flags), 0x38);
    assert_eq!(offset_of!(ScriptedAnimArgs, task_flags), 0x40);
    assert_eq!(offset_of!(ScriptedAnimArgs, ik_flags), 0x48);
    assert_eq!(offset_of!(ScriptedAnimArgs, mover_blend_out), 0x50);

    assert_eq!(game::compute_play_flags(true, false), (game::AF_LOOPING, 0));
    assert_eq!(game::compute_play_flags(false, false), (0, 0));
    assert_eq!(
        game::compute_play_flags(true, true),
        (
            game::AF_LOOPING | game::AF_UPPERBODY | game::AF_ENABLE_PLAYER_CONTROL,
            game::TASK_FLAG_SECONDARY
        )
    );
    assert_eq!(
        game::compute_play_flags(false, true),
        (
            game::AF_UPPERBODY | game::AF_ENABLE_PLAYER_CONTROL,
            game::TASK_FLAG_SECONDARY
        )
    );
}

#[test]
fn auto_stop_decision_logic_covers_all_guards_and_triggers() {
    use game::{AUTO_STOP_GRACE, MoveInput, auto_stop_reason};
    let past_grace = AUTO_STOP_GRACE + Duration::from_millis(50);
    let in_grace = Duration::from_millis(100);

    let moving_stick = MoveInput {
        move_ud: 0.6,
        ..Default::default()
    };
    let tiny_drift = MoveInput {
        move_lr: 0.15,
        move_ud: -0.20,
        ..Default::default()
    };
    let wasd = MoveInput {
        move_key: true,
        ..Default::default()
    };
    let sprint = MoveInput {
        sprint: true,
        ..Default::default()
    };
    let jump = MoveInput {
        jump: true,
        ..Default::default()
    };
    let enter_veh = MoveInput {
        enter_vehicle: true,
        ..Default::default()
    };

    // Triggers when full-body, our anim, toggle ON, menu closed, past grace
    assert_eq!(auto_stop_reason(true, true, false, false, past_grace, moving_stick), Some("move"));
    assert_eq!(auto_stop_reason(true, true, false, false, past_grace, wasd), Some("move"));
    assert_eq!(auto_stop_reason(true, true, false, false, past_grace, sprint), Some("sprint"));
    assert_eq!(auto_stop_reason(true, true, false, false, past_grace, jump), Some("jump"));
    assert_eq!(auto_stop_reason(true, true, false, false, past_grace, enter_veh), Some("enter_vehicle"));

    // Ignores deadzone stick drift and idle input
    assert_eq!(auto_stop_reason(true, true, false, false, past_grace, tiny_drift), None);
    assert_eq!(auto_stop_reason(true, true, false, false, past_grace, MoveInput::default()), None);

    // Guards: toggle OFF, not our anim, upper-body mode, menu open, inside grace window
    assert_eq!(auto_stop_reason(false, true, false, false, past_grace, moving_stick), None);
    assert_eq!(auto_stop_reason(true, false, false, false, past_grace, moving_stick), None);
    assert_eq!(auto_stop_reason(true, true, true, false, past_grace, moving_stick), None);
    assert_eq!(auto_stop_reason(true, true, false, true, past_grace, moving_stick), None);
    assert_eq!(auto_stop_reason(true, true, false, false, in_grace, moving_stick), None);
}

#[test]
fn ui_hierarchy_stop_row_options_and_enter_toggle() {
    let mut m = Menu::fake();
    let root = tabs::ANIMATIONS_BASE + LOCAL_ROOT;
    m.page = root;
    m.row = 0;
    m.top = 0;
    let root_labels: Vec<_> = (0..m.count()).map(|r| m.row_view(r).label).collect();
    assert_eq!(
        &root_labels[..6],
        [
            "Search",
            "Stop Animation",
            "Loop",
            "Upper Body Only",
            "Stop When Moving",
            "Dances"
        ]
    );
    assert_eq!(m.row_view(ROOT_ROW_SEARCH).label, "Search");
    assert!(!m.fav_target_at(ROOT_ROW_SEARCH).is_some());
    assert_eq!(m.row_view(ROOT_ROW_STOP).label, "Stop Animation");
    assert_eq!(m.row_view(ROOT_ROW_LOOP).label, "Loop");
    assert_eq!(m.row_view(ROOT_ROW_UPPER).label, "Upper Body Only");
    assert_eq!(m.row_view(ROOT_ROW_STOP_MOVING).label, "Stop When Moving");
    assert!(m.tabs.animations.stop_when_moving);

    // Toggle Loop, Upper Body Only, and Stop When Moving
    m.row = ROOT_ROW_LOOP;
    m.press(ENTER);
    assert!(!m.tabs.animations.loop_anim);
    m.row = ROOT_ROW_UPPER;
    m.press(RIGHT);
    assert!(m.tabs.animations.upper_body);
    assert!(!m.tabs.animations.stop_when_moving);
    m.row = ROOT_ROW_STOP_MOVING;
    m.press(ENTER);
    assert!(m.tabs.animations.stop_when_moving);
    assert!(!m.tabs.animations.upper_body);
    assert!(m.tabs.animations.dirty);

    // Walk every Category -> Subcategory -> clips, verify Stop row at top, Enter toggle, and Back navigation
    for cat in 0..CATEGORY_COUNT {
        m.page = root;
        m.row = ROOT_ROW_CAT_BASE + cat;
        assert_eq!(m.row_view(m.row).label, CATEGORIES[cat]);
        m.press(ENTER);
        let cat_page = tabs::ANIMATIONS_BASE + LOCAL_CAT_BASE + cat;
        assert_eq!(m.page, cat_page);
        assert_eq!(m.row_view(CHILD_ROW_STOP).label, "Stop Animation");

        let subs = catalog::catalog().subcategories_of(cat);
        for (slot, &sub) in subs.iter().enumerate() {
            m.page = cat_page;
            m.row = CHILD_ROW_ITEM_BASE + slot;
            assert_eq!(m.row_view(m.row).label, SUBCATEGORIES[sub].name);
            m.press(ENTER);
            let sub_page = tabs::ANIMATIONS_BASE + LOCAL_SUB_BASE + sub;
            assert_eq!(m.page, sub_page);
            assert_eq!(m.row_view(CHILD_ROW_STOP).label, "Stop Animation");

            let clips = catalog::catalog().entries_in_sub(sub);
            assert!(clips.len() >= 2);

            // Enter on first clip plays it
            m.row = CHILD_ROW_ITEM_BASE;
            m.press(ENTER);
            assert_eq!(m.tabs.animations.active, Some(clips[0]));
            assert!(matches!(
                m.row_view(CHILD_ROW_ITEM_BASE).widget,
                Widget::Action { verb: "Playing" }
            ));

            // Enter on the SAME playing clip stops it (toggle!)
            m.press(ENTER);
            assert_eq!(m.tabs.animations.active, None);
            assert!(matches!(
                m.row_view(CHILD_ROW_ITEM_BASE).widget,
                Widget::Action { verb: "Play" }
            ));

            // Enter on clip 0 then Enter on clip 1 switches to clip 1
            m.press(ENTER);
            assert_eq!(m.tabs.animations.active, Some(clips[0]));
            m.row = CHILD_ROW_ITEM_BASE + 1;
            m.press(ENTER);
            assert_eq!(m.tabs.animations.active, Some(clips[1]));

            // Stop row stops clip 1
            m.row = CHILD_ROW_STOP;
            m.press(ENTER);
            assert_eq!(m.tabs.animations.active, None);

            // Back returns to the subcategory link on the category page
            m.press(BACK);
            assert_eq!(m.page, cat_page);
            assert_eq!(m.row, CHILD_ROW_ITEM_BASE + slot);
        }

        // Back from category page returns to category link on root
        m.press(BACK);
        assert_eq!(m.page, root);
        assert_eq!(m.row, ROOT_ROW_CAT_BASE + cat);
    }
}

#[test]
fn search_and_favorites_work_with_subcategories_and_toggle() {
    let mut m = Menu::fake();

    // Existing category-page tokens survive unchanged
    assert_eq!(
        Fav::decode("page:AnimationsDances"),
        Some(Fav::Page(tabs::ANIMATIONS_BASE + LOCAL_CAT_BASE))
    );
    assert_eq!(
        Fav::decode("row:Animations.Stop"),
        Some(Fav::Row(ROW_STOP))
    );

    // Pin a clip inside Dances > Hip Hop
    let hiphop_page = tabs::ANIMATIONS_BASE + LOCAL_SUB_BASE;
    m.page = hiphop_page;
    m.row = CHILD_ROW_ITEM_BASE;
    let first_label = m.row_view(m.row).label;
    m.press(FAV);
    assert_eq!(m.favorites.len(), 1);
    let fav = m.favorites[0];
    let token = fav.encode().expect("animation clip fav must encode");
    assert!(token.starts_with("row:Animations.clip_"), "token={token}");
    assert_eq!(Fav::decode(&token), Some(fav));

    // Activate pinned animation from Favorites page: plays, then Enter again toggles it off!
    m.page = tabs::FAV_PAGE;
    m.row = 0;
    assert_eq!(m.row_view(0).label, first_label);
    m.press(ENTER);
    let first_idx = catalog::catalog().entries_in_sub(0)[0];
    assert_eq!(m.tabs.animations.active, Some(first_idx));
    m.press(ENTER);
    assert_eq!(m.tabs.animations.active, None);

    // Search finds clips across subcategories (e.g. "pushups" under Animations / Fitness / Bodyweight & Warmup)
    m.page = tabs::SEARCH_BASE;
    for ch in b"PUSHUPS" {
        assert!(m.type_key(*ch as u32));
    }
    m.press(DOWN);
    let hit_view = m.row_view(m.row);
    assert_eq!(hit_view.label, "Pushups");
    m.press(ENTER);
    let active_idx = m.tabs.animations.active.expect("Search ENTER should play Pushups");
    assert_eq!(catalog::catalog().entries[active_idx].label, "Pushups");
    // Pressing Enter again in Search stops Pushups!
    m.press(ENTER);
    assert_eq!(m.tabs.animations.active, None);
}

#[test]
fn catalog_search_ranks_prefix_word_prefix_and_substring() {
    let cat = catalog::catalog();
    let idx_of = |label: &str| {
        cat.entries
            .iter()
            .position(|e| e.label == label)
            .unwrap_or_else(|| panic!("missing catalog label {label}"))
    };
    let pushups = idx_of("Pushups");
    let burpee = idx_of("Burpee Pushup");

    assert!(catalog::search("").is_empty());
    assert!(catalog::search("   ").is_empty());

    let prefix = catalog::search("PUSH");
    assert_eq!(prefix.first().copied(), Some(pushups));
    assert_eq!(catalog::search("PUSH"), catalog::search("push"));

    let word_prefix = catalog::search("pushup");
    let p = word_prefix.iter().position(|&i| i == pushups).unwrap();
    let b = word_prefix.iter().position(|&i| i == burpee).unwrap();
    assert!(p < b, "label prefix must rank before word prefix: {word_prefix:?}");

    let substring = catalog::search("hup");
    assert!(substring.contains(&pushups));
    assert!(substring.contains(&burpee));
}

#[test]
fn animations_search_plays_favorites_and_returns_to_root() {
    let cat = catalog::catalog();
    let pushups = cat
        .entries
        .iter()
        .position(|e| e.label == "Pushups")
        .unwrap();
    let entry = &cat.entries[pushups];
    let sub = entry.subcategory;
    let root = tabs::ANIMATIONS_BASE + LOCAL_ROOT;
    let mut m = Menu::fake();
    m.page = root;

    // Root row 0 opens the empty search page, and Back returns to root.
    assert_eq!(m.row_view(0).label, "Search");
    m.press(ENTER);
    assert_eq!(m.page, tabs::search::ANIMATIONS);
    assert_eq!(m.row, 0);
    assert_eq!(m.count(), 1);
    assert_eq!(m.row_view(0).label, "Type to search");
    assert!(!m.type_key(BACK));
    m.press(BACK);
    assert_eq!(m.page, root);
    assert_eq!(m.row, 0);

    // Live results as the query is typed.
    m.press(ENTER);
    for ch in b"PUSH" {
        assert!(m.type_key(*ch as u32));
    }
    let hit_count = m.count();
    assert!(hit_count > 1);
    assert_eq!(m.row_view(1).label, "Pushups");
    let search = tabs::TABS.iter().find(|t| t.id() == "search").unwrap();
    let want_path = format!(
        "{} / {}",
        CATEGORIES[entry.category], SUBCATEGORIES[sub].name
    );
    assert_eq!(search.subtitle(&m, 1), Some(want_path.as_str()));

    // Favorite on a hit pins the real clip row.
    m.row = 1;
    m.press(FAV);
    assert_eq!(m.favorites, vec![Fav::Row(ROW_CLIP_BASE + pushups)]);

    // ENTER on a hit plays the same catalog index as entering through its category.
    m.press(ENTER);
    assert_eq!(m.tabs.animations.active, Some(pushups));
    let mut via_category = Menu::fake();
    let slot = cat
        .entries_in_sub(sub)
        .iter()
        .position(|&i| i == pushups)
        .unwrap();
    via_category.page = tabs::ANIMATIONS_BASE + LOCAL_SUB_BASE + sub;
    via_category.row = CHILD_ROW_ITEM_BASE + slot;
    assert_eq!(via_category.row_view(via_category.row).label, "Pushups");
    via_category.press(ENTER);
    assert_eq!(
        m.tabs.animations.active,
        via_category.tabs.animations.active
    );

    // ENTER again toggles the playing clip off, like the category row.
    m.press(ENTER);
    assert_eq!(m.tabs.animations.active, None);

    // Back from a hit returns to root; query and results remain while the menu is open.
    assert!(!m.type_key(BACK));
    m.press(BACK);
    assert_eq!(m.page, root);
    assert_eq!(m.row, 0);
    m.press(ENTER);
    assert_eq!(m.page, tabs::search::ANIMATIONS);
    assert_eq!(m.count(), hit_count);
    assert_eq!(m.row_view(0).label, "push_");
    assert_eq!(m.row_view(1).label, "Pushups");
}

#[test]
fn ini_save_load_and_reset_defaults() {
    let mut m = Menu::fake();
    m.tabs.animations.loop_anim = false;
    m.tabs.animations.upper_body = true;
    m.tabs.animations.stop_when_moving = false;
    m.tabs.animations.dirty = true;

    let mut ini_text = String::new();
    TAB.save(&m, &mut ini_text);
    assert!(ini_text.contains("[Animations]"), "ini_text={ini_text}");

    let tmp = std::env::temp_dir().join("modmenu_anim_87b_test.ini");
    std::fs::write(&tmp, &ini_text).unwrap();
    assert_eq!(
        crate::ini::read_key(&tmp, "Animations", "Loop").unwrap().as_deref(),
        Some("0")
    );
    assert_eq!(
        crate::ini::read_key(&tmp, "Animations", "UpperBody").unwrap().as_deref(),
        Some("1")
    );
    assert_eq!(
        crate::ini::read_key(&tmp, "Animations", "StopWhenMoving")
            .unwrap()
            .as_deref(),
        Some("0")
    );

    let mut m2 = Menu::fake();
    TAB.load(&mut m2, &tmp);
    assert!(!m2.tabs.animations.loop_anim);
    assert!(m2.tabs.animations.upper_body);
    assert!(!m2.tabs.animations.stop_when_moving);

    TAB.reset_defaults(&mut m2);
    assert!(m2.tabs.animations.loop_anim);
    assert!(!m2.tabs.animations.upper_body);
    assert!(m2.tabs.animations.stop_when_moving);
    assert!(m2.tabs.animations.dirty);
}

#[test]
fn upper_body_and_stop_when_moving_are_mutually_exclusive() {
    let mut m = Menu::fake();
    assert!(m.tabs.animations.stop_when_moving && !m.tabs.animations.upper_body);
    super::toggle_upper(&mut m);
    assert!(m.tabs.animations.upper_body && !m.tabs.animations.stop_when_moving);
    super::toggle_stop_when_moving(&mut m);
    assert!(m.tabs.animations.stop_when_moving && !m.tabs.animations.upper_body);
}

#[test]
fn embedded_scenario_catalog_has_742_unique_entries_and_matching_pages() {
    let cat = scenarios::catalog();
    assert_eq!(cat.entries.len(), 742);
    assert_eq!(cat.by_group.len(), SCENARIO_GROUP_COUNT);
    assert_eq!(PAGES.len(), PAGE_COUNT);
    assert_eq!(PAGES[LOCAL_SCENARIOS_ROOT].name, "Scenarios");
    assert_eq!(PAGES[LOCAL_SCENARIOS_ROOT].heading, "ANIMATIONS / SCENARIOS");

    for (gi, def) in SCENARIO_GROUPS.iter().enumerate() {
        let page_def = &PAGES[LOCAL_SCENARIO_GROUP_BASE + gi];
        assert_eq!(page_def.name, def.name);
        assert_eq!(page_def.heading, def.heading);
    }

    let mut labels = HashSet::new();
    let mut raws = HashSet::new();
    let mut hashes = HashSet::new();
    let mut seen_indices = HashSet::new();
    for (gi, bucket) in cat.by_group.iter().enumerate() {
        assert!(!bucket.is_empty(), "scenario group {} is empty", SCENARIO_GROUPS[gi].name);
        for &idx in bucket {
            assert!(seen_indices.insert(idx), "scenario {idx} in multiple groups");
            let e = &cat.entries[idx];
            assert_eq!(e.group, gi);
            assert!(!e.label.is_empty());
            assert!(!e.raw_name.is_empty());
            assert_ne!(e.hash, 0);
            assert_eq!(e.hash, catalog::joaat(&e.raw_name));
            assert!(labels.insert(e.label.to_ascii_lowercase()), "dup label {}", e.label);
            assert!(raws.insert(e.raw_name.to_ascii_lowercase()), "dup raw {}", e.raw_name);
            assert!(hashes.insert(e.hash), "dup hash 0x{:08x}", e.hash);
        }
    }
    assert_eq!(seen_indices.len(), 742);

    // Spot-check verified GTA VI 1.0.2.1 scenario hashes.
    for (raw, want_hash) in [
        ("stand_dance_hiphop_high", 0xA922_7024u32),
        ("sit_chair", 0xCE25_30B4u32),
        ("stand_smoke", 0x53C5_566Fu32),
        ("carry_pickup_box_1", 0x779A_F551u32),
    ] {
        let idx = cat.find_by_hash(want_hash).unwrap_or_else(|| panic!("missing {raw}"));
        assert_eq!(cat.entries[idx].raw_name, raw);
    }
}

#[test]
fn scenario_catalog_parser_rejects_malformed_duplicates_and_empty_groups() {
    let base_valid = SCENARIO_GROUPS
        .iter()
        .enumerate()
        .map(|(i, grp)| format!("{} | Scenario Item {i} | scen_raw_{i}", grp.name))
        .collect::<Vec<_>>()
        .join("\n");
    let parsed = scenarios::parse_catalog(&base_valid).expect("valid fixture should parse");
    assert_eq!(parsed.entries.len(), SCENARIO_GROUP_COUNT);

    let dup_label = format!("{base_valid}\nSitting | Scenario Item 0 | scen_raw_unique");
    assert!(scenarios::parse_catalog(&dup_label).unwrap_err().contains("duplicate scenario label"));

    let dup_raw = format!("{base_valid}\nSitting | Unique Label | scen_raw_0");
    assert!(scenarios::parse_catalog(&dup_raw).unwrap_err().contains("duplicate scenario raw_name"));

    let bad_group = format!("{base_valid}\nNoSuchGroup | Foo | bar");
    assert!(scenarios::parse_catalog(&bad_group).unwrap_err().contains("unknown scenario group"));

    let bad_cols = format!("{base_valid}\nSitting | MissingRaw");
    assert!(scenarios::parse_catalog(&bad_cols).unwrap_err().contains("expected 3"));

    let empty_field = format!("{base_valid}\nSitting |  | raw_x");
    assert!(scenarios::parse_catalog(&empty_field).unwrap_err().contains("empty label or raw_name"));

    let empty_group = "Sitting | Only One | sit_only\n";
    assert!(scenarios::parse_catalog(empty_group).unwrap_err().contains("is empty"));
}

#[test]
fn scenario_start_args_and_loop_poll_decision_cover_all_branches() {
    use scenarios::{
        PollDecision, SCENARIO_DURATION_LOOP_MS, SCENARIO_DURATION_ONCE_MS, SCENARIO_START_GRACE,
        build_start_args, evaluate_scenario_poll,
    };

    let ped = [0x1122_3344_5566_7788u64, 0x99AA_BBCC_DDEE_FF00u64];
    let hash = 0xCE25_30B4u32;

    let loop_args = build_start_args(ped, hash, true, true);
    assert_eq!(loop_args[0], ped[0]);
    assert_eq!(loop_args[1], ped[1]);
    assert_eq!(loop_args[2], hash as u64);
    assert_eq!(loop_args[3], (SCENARIO_DURATION_LOOP_MS as u32) as u64);
    assert_eq!(loop_args[4], 1);
    assert_eq!(loop_args[5], 0);
    assert_eq!(loop_args[6], (-1.0f32).to_bits() as u64);
    assert_eq!(loop_args[7], 0);

    let once_args = build_start_args(ped, hash, false, false);
    assert_eq!(once_args[3], (SCENARIO_DURATION_ONCE_MS as u32) as u64);
    assert_eq!(once_args[4], 0);

    let in_grace = Duration::from_millis(500);
    let past_grace = SCENARIO_START_GRACE + Duration::from_millis(100);
    let short_cd = Duration::from_millis(200);
    let long_cd = Duration::from_millis(2000);

    assert_eq!(
        evaluate_scenario_poll(true, false, true, in_grace, short_cd),
        PollDecision::ObservedActive
    );
    assert_eq!(
        evaluate_scenario_poll(true, false, false, in_grace, long_cd),
        PollDecision::KeepWaiting
    );
    assert_eq!(
        evaluate_scenario_poll(true, true, false, past_grace, long_cd),
        PollDecision::RestartLoop
    );
    assert_eq!(
        evaluate_scenario_poll(true, true, false, past_grace, short_cd),
        PollDecision::KeepWaiting
    );
    // Never observed active past grace -> clear rather than infinite-retry.
    assert_eq!(
        evaluate_scenario_poll(true, false, false, past_grace, long_cd),
        PollDecision::ClearFinished
    );
    // Loop OFF + ended -> clear cleanly.
    assert_eq!(
        evaluate_scenario_poll(false, true, false, past_grace, long_cd),
        PollDecision::ClearFinished
    );
}

#[test]
fn scenarios_ui_navigation_play_switch_stop_and_cross_clear_with_animations() {
    let mut m = Menu::fake();
    let root = tabs::ANIMATIONS_BASE + LOCAL_ROOT;
    let scen_root = tabs::ANIMATIONS_BASE + LOCAL_SCENARIOS_ROOT;

    // Animations root exposes Scenarios link at ROOT_ROW_SCENARIOS.
    m.page = root;
    m.row = ROOT_ROW_SCENARIOS;
    assert_eq!(m.row_view(ROOT_ROW_SCENARIOS).label, "Scenarios");
    m.press(ENTER);
    assert_eq!(m.page, scen_root);

    // Scenarios root layout: Search Scenarios, Stop Scenario, Loop Scenario, then 10 groups.
    assert_eq!(m.row_view(SCEN_ROW_SEARCH).label, "Search Scenarios");
    assert!(m.fav_target_at(SCEN_ROW_SEARCH).is_none());
    assert_eq!(m.row_view(SCEN_ROW_STOP).label, "Stop Scenario");
    assert!(matches!(
        m.row_view(SCEN_ROW_STOP).widget,
        Widget::Action { verb: "Clear" }
    ));
    assert_eq!(m.row_view(SCEN_ROW_LOOP).label, "Loop Scenario");
    assert!(m.tabs.animations.scenario_loop);

    // Toggle Loop Scenario.
    m.row = SCEN_ROW_LOOP;
    m.press(ENTER);
    assert!(!m.tabs.animations.scenario_loop);
    assert!(m.tabs.animations.dirty);
    m.press(RIGHT);
    assert!(m.tabs.animations.scenario_loop);

    // Walk every group: Stop row at top, Play / toggle / switch / Stop, Back navigation.
    for grp in 0..SCENARIO_GROUP_COUNT {
        m.page = scen_root;
        m.row = SCEN_ROW_GROUP_BASE + grp;
        assert_eq!(m.row_view(m.row).label, SCENARIO_GROUPS[grp].name);
        m.press(ENTER);
        let grp_page = tabs::ANIMATIONS_BASE + LOCAL_SCENARIO_GROUP_BASE + grp;
        assert_eq!(m.page, grp_page);
        assert_eq!(m.row_view(CHILD_ROW_STOP).label, "Stop Scenario");

        let items = scenarios::catalog().entries_in_group(grp);
        assert!(items.len() >= 2);

        // Play first scenario -> active & verb Playing + Stop subtitle names it.
        m.row = CHILD_ROW_ITEM_BASE;
        m.press(ENTER);
        assert_eq!(m.tabs.animations.active_scenario, Some(items[0]));
        assert!(matches!(
            m.row_view(CHILD_ROW_ITEM_BASE).widget,
            Widget::Action { verb: "Playing" }
        ));
        assert!(matches!(
            m.row_view(CHILD_ROW_STOP).widget,
            Widget::Action { verb: "Stop" }
        ));
        assert_eq!(
            TAB.subtitle(&m, CHILD_ROW_STOP),
            Some(scenarios::catalog().entries[items[0]].label.as_str())
        );

        // Enter on SAME scenario toggles it off.
        m.press(ENTER);
        assert_eq!(m.tabs.animations.active_scenario, None);

        // Switch from item 0 to item 1.
        m.press(ENTER);
        assert_eq!(m.tabs.animations.active_scenario, Some(items[0]));
        m.row = CHILD_ROW_ITEM_BASE + 1;
        m.press(ENTER);
        assert_eq!(m.tabs.animations.active_scenario, Some(items[1]));

        // Stop row clears active scenario.
        m.row = CHILD_ROW_STOP;
        m.press(ENTER);
        assert_eq!(m.tabs.animations.active_scenario, None);

        // Back returns to group link on Scenarios root.
        m.press(BACK);
        assert_eq!(m.page, scen_root);
        assert_eq!(m.row, SCEN_ROW_GROUP_BASE + grp);
    }

    // Back from Scenarios root returns to Scenarios link on Animations root.
    m.press(BACK);
    assert_eq!(m.page, root);
    assert_eq!(m.row, ROOT_ROW_SCENARIOS);

    // Cross-clearing between Animations clips and Scenarios.
    let clip0 = catalog::catalog().entries_in_sub(0)[0];
    let scen0 = scenarios::catalog().entries_in_group(0)[0];
    play_anim(&mut m, clip0);
    assert_eq!(m.tabs.animations.active, Some(clip0));
    assert_eq!(m.tabs.animations.active_scenario, None);
    assert_eq!(TAB.home_status(&m), Some(true));
    play_scenario(&mut m, scen0);
    assert_eq!(m.tabs.animations.active, None);
    assert_eq!(m.tabs.animations.active_scenario, Some(scen0));
    assert_eq!(TAB.home_status(&m), Some(true));
    stop_scenario(&mut m, "user");
    assert_eq!(m.tabs.animations.active_scenario, None);
    assert_eq!(TAB.home_status(&m), None);

    // Unavailable gating in live mode when ViceHook natives are not initialized.
    m.live = true;
    m.page = scen_root;
    assert!(!m.row_view(SCEN_ROW_STOP).available);
    assert!(m.row_view(SCEN_ROW_SEARCH).available);
    assert!(m.row_view(SCEN_ROW_LOOP).available);
    m.page = tabs::ANIMATIONS_BASE + LOCAL_SCENARIO_GROUP_BASE;
    assert!(!m.row_view(CHILD_ROW_STOP).available);
    assert!(!m.row_view(CHILD_ROW_ITEM_BASE).available);
}

#[test]
fn scenarios_search_favorites_and_ini_roundtrip() {
    let cat = scenarios::catalog();
    let sit_chair = cat.find_by_hash(0xCE25_30B4).expect("sit_chair present");

    assert!(scenarios::search("").is_empty());
    assert!(scenarios::search("   ").is_empty());

    // Prefix, raw name, and multi-token search all find expected entries.
    let prefix = scenarios::search("sit chair");
    assert_eq!(prefix.first().copied(), Some(sit_chair));
    let by_raw = scenarios::search("stand_dance_hiphop_high");
    assert_eq!(by_raw.len(), 1);
    assert_eq!(cat.entries[by_raw[0]].raw_name, "stand_dance_hiphop_high");
    let multi = scenarios::search("sit sandwich");
    assert!(
        multi
            .iter()
            .any(|&i| cat.entries[i].raw_name.contains("sandwich")),
        "multi-token search should find sit sandwich: {multi:?}"
    );

    // Search Scenarios page flow.
    let scen_root = tabs::ANIMATIONS_BASE + LOCAL_SCENARIOS_ROOT;
    let mut m = Menu::fake();
    m.page = scen_root;
    m.row = SCEN_ROW_SEARCH;
    m.press(ENTER);
    assert_eq!(m.page, tabs::search::SCENARIOS);
    assert_eq!(m.count(), 1);
    assert_eq!(m.row_view(0).label, "Type to search");

    for ch in b"SIT CHAIR" {
        assert!(m.type_key(*ch as u32));
    }
    assert!(m.count() > 1);
    assert_eq!(m.row_view(1).label, cat.entries[sit_chair].label);

    let search_tab = tabs::TABS.iter().find(|t| t.id() == "search").unwrap();
    assert_eq!(search_tab.subtitle(&m, 1), Some("Scenarios / Sitting"));

    // Pin from Search Scenarios and verify token round-trip + playback toggle.
    m.row = 1;
    m.press(FAV);
    assert_eq!(m.favorites, vec![Fav::Row(ROW_SCENARIO_BASE + sit_chair)]);
    let tok = m.favorites[0].encode().expect("scenario fav encodes");
    assert_eq!(tok, "row:Animations.scen_ce2530b4");
    assert_eq!(Fav::decode(&tok), Some(m.favorites[0]));

    m.press(ENTER);
    assert_eq!(m.tabs.animations.active_scenario, Some(sit_chair));
    m.press(ENTER);
    assert_eq!(m.tabs.animations.active_scenario, None);

    // Back returns to Scenarios root.
    m.press(BACK);
    assert_eq!(m.page, scen_root);
    assert_eq!(m.row, SCEN_ROW_SEARCH);

    // INI save/load/reset round-trip for ScenarioLoop.
    m.tabs.animations.scenario_loop = false;
    m.tabs.animations.dirty = true;
    let mut ini_text = String::new();
    TAB.save(&m, &mut ini_text);
    assert!(ini_text.contains("ScenarioLoop = 0"), "{ini_text}");

    let tmp = std::env::temp_dir().join("modmenu_scen_ini_test.ini");
    std::fs::write(&tmp, &ini_text).unwrap();
    let mut m2 = Menu::fake();
    TAB.load(&mut m2, &tmp);
    assert!(!m2.tabs.animations.scenario_loop);
    TAB.reset_defaults(&mut m2);
    assert!(m2.tabs.animations.scenario_loop);
    let _ = std::fs::remove_file(&tmp);
}
