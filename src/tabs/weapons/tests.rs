use super::*;
use crate::keys::{BACK, DOWN, ENTER, FAV, LEFT, RIGHT, UP};
use crate::core::menu::full_entries;
use crate::menu::{Fav, HOME_PAGE, Menu};
use crate::tabs::favorites::FAV_PAGE;
use std::collections::HashSet;

#[test]
fn category_left_wraps_and_right_opens_workbench() {
    let mut m = Menu::fake();
    m.page = CATEGORY_BASE;
    assert_eq!(m.page_name(), "Handguns");
    assert_eq!(m.count(), 14);
    m.press(RIGHT);
    assert_eq!(m.page, global_of_local(bench::WORK));
    m.press(BACK);
    assert_eq!(m.page,CATEGORY_BASE);
    m.press(LEFT);
    assert_eq!(m.page, CATEGORY_BASE + 7);
    m.press(LEFT);
    assert_eq!(m.page, CATEGORY_BASE + 6);
    // Rotation resets the cursor and scroll on the new category page.
    m.row = 3;
    m.top = 3;
    rotate_category(&mut m,true);
    assert_eq!(m.page, CATEGORY_BASE + 7);
    assert_eq!((m.row, m.top), (0, 0));
    // Enter on a weapon row equips it (preview path: available and action row).
    let idx = m.index(0);
    assert!(is_weapon_row(idx));
    assert!(is_action(idx));
    assert_eq!(m.row_label(idx), "Aluminum Bat");
}

#[test]
fn attachment_page_groups_and_subpages() {
    let mut m = Menu::fake();
    m.page = LOADOUT_PAGE;
    m.row = 3;
    m.press(ENTER);
    assert_eq!(m.page, LAST_WEAPONS_PAGE);
    // Top page lists only the groups the held weapon has, as page links.
    let groups = present_groups(held(&m));
    assert_eq!(m.count(), groups.len());
    assert!(groups.len() > 1);
    assert!(matches!(m.fav_target_at(0), Some(Fav::Page(p)) if p == m.page + 1 + groups[0]));
    // Every part of the weapon is in exactly one group page.
    let total: usize = groups.iter().map(|&g| group_positions(held(&m), g).len()).sum();
    assert_eq!(total, held(&m).choices().len());
    // Enter opens the sub-page; Back returns to the same row.
    m.row = 1;
    m.press(ENTER);
    assert_eq!(m.page, LAST_WEAPONS_PAGE + 1 + groups[1]);
    assert_eq!(m.count(), group_positions(held(&m), groups[1]).len());
    assert!(matches!(m.fav_target_at(0), Some(Fav::Local(p, _)) if p == m.page));
    assert_ne!(m.index(0), PLACEHOLDER_INDEX);
    m.press(BACK);
    assert_eq!((m.page, m.row), (LAST_WEAPONS_PAGE, 1));
    // Page tokens round-trip for every group page.
    for g in 0..data::GROUPS.len() {
        let page = LAST_WEAPONS_PAGE + 1 + g;
        assert_eq!(decode_page_token(page_token(page).unwrap()), Some(page));
        assert_eq!(page_name(page), Some(data::GROUPS[g]));
    }
}

#[test]
fn auto_suppressor_is_default_off_and_persisted() {
    let m = Menu::fake();
    assert_eq!(m.tabs.weapons.values[OPT_AUTO_SUPPRESSOR], 0.0);
    assert_eq!(m.tabs.weapons.values[OPT_WEAPONS_ANYWHERE], 0.0);
    assert!(is_persisted(OPT_AUTO_SUPPRESSOR) && is_switch(OPT_BASE + OPT_AUTO_SUPPRESSOR));
    assert!(is_persisted(OPT_WEAPONS_ANYWHERE) && is_switch(OPT_BASE + OPT_WEAPONS_ANYWHERE));
    assert_eq!(OPT_KEYS[OPT_WEAPONS_ANYWHERE], "WeaponsAnywhere");
    let mut st = State::default();
    st.set(OPT_AUTO_SUPPRESSOR, 1.0);
    let mut ini = String::new();
    patch_ini(&st, &mut ini);
    assert!(ini.contains("AutoSuppressor"));
    assert!(ini.contains("true"));
    let mut m = Menu::fake();
    m.tabs.weapons.values[OPT_WEAPONS_ANYWHERE] = 1.0;
    m.page = WEAPONS_PAGE;
    m.row = 10; // Tools row: Weapons Anywhere
    assert!(opt_available(OPT_WEAPONS_ANYWHERE, false));
    assert_eq!(TAB.decode_row("Weapons", "WeaponsAnywhere"), Some(OPT_BASE + OPT_WEAPONS_ANYWHERE));
}

#[test]
fn section_headers_are_not_selectable() {
    let mut m = Menu::fake();
    m.page = ARMORY_PAGE;
    assert_eq!(m.count(), 10);
    // Fully Kitted and Auto Suppressor are standalone top rows; no header.
    let expected = (0..10).map(Entry::Row).collect::<Vec<_>>();
    assert_eq!(full_entries(&m), expected);
    assert!(!full_entries(&m).iter().any(|e| matches!(e, Entry::Header(_))));
    assert_eq!(subpage_target(&m, ARMORY_PAGE, 0), None);
    assert_eq!(subpage_target(&m, ARMORY_PAGE, 1), None);
    assert_eq!(subpage_target(&m, ARMORY_PAGE, 2), Some(CATEGORY_BASE));
    assert_eq!(subpage_target(&m, ARMORY_PAGE, 9), Some(CATEGORY_BASE + 7));
    assert_eq!(m.index(0), OPT_BASE + OPT_FULLY_KITTED);
    assert_eq!(m.index(1), OPT_BASE + OPT_AUTO_SUPPRESSOR);
    assert_eq!(m.value_at(m.index(0)), Some(0.0));
    assert_eq!(m.value_at(m.index(1)), Some(0.0));
    assert_eq!(m.row_view(0).label, "Fully Kitted");
    assert_eq!(m.row_view(1).label, "Auto Suppressor");
    assert_eq!(m.row_view(2).label, "Handguns");
    assert!(matches!(m.row_view(0).widget, Widget::Switch { .. }));
    assert!(matches!(m.row_view(1).widget, Widget::Switch { .. }));
    assert!(matches!(m.row_view(2).widget, Widget::Link));
    // Toggling the standalone options still uses their existing switch behavior.
    m.row = 0;
    m.press(ENTER);
    assert_eq!(m.value_at(m.index(0)), Some(1.0));
    m.press(ENTER);
    assert_eq!(m.value_at(m.index(0)), Some(0.0));
    m.row = 1;
    m.press(ENTER);
    assert_eq!(m.value_at(m.index(1)), Some(1.0));
    m.press(ENTER);
    assert_eq!(m.value_at(m.index(1)), Some(0.0));
    // Cursor walks the flat list from the top options into the categories.
    m.row = 0;
    for want in [1, 2, 3, 4, 5, 6, 7, 8, 9] {
        m.press(DOWN);
        assert_eq!(m.row, want);
    }
    m.press(DOWN);
    assert_eq!(m.row, 0);
    m.press(UP);
    assert_eq!(m.row, 9);
    // Category children return focus to their offset Armory row.
    m.page = CATEGORY_BASE + 7;
    m.press(BACK);
    assert_eq!((m.page, m.row), (ARMORY_PAGE, 9));

    m.page = LOADOUT_PAGE;
    m.row = 0;
    m.top = 0;
    assert_eq!(m.count(), 7);
    assert_eq!(
        full_entries(&m),
        vec![
            Entry::Header("Weapon in Hand"),
            Entry::Row(0),
            Entry::Row(1),
            Entry::Row(2),
            Entry::Row(3),
            Entry::Row(4),
            Entry::Header("Inventory"),
            Entry::Row(5),
            Entry::Row(6),
        ]
    );
    m.press(UP);
    assert_eq!(m.row, 6);
    m.press(DOWN);
    assert_eq!(m.row, 0);
    for _ in 0..12 {
        m.press(DOWN);
        assert!(m.row < m.count());
    }

    // The effect switches and Gore link stay on the main page.
    m.page = WEAPONS_PAGE;
    m.row = 0;
    m.top = 0;
    assert_eq!(m.count(), 12);
    assert_eq!(
        full_entries(&m),
        vec![
            Entry::Header("Equipment"),
            Entry::Row(0),
            Entry::Row(1),
            Entry::Row(2),
            Entry::Row(3),
            Entry::Header("Ammo"),
            Entry::Row(4),
            Entry::Row(5),
            Entry::Row(6),
            Entry::Row(7),
            Entry::Header("Effects"),
            Entry::Row(8),
            Entry::Row(9),
            Entry::Row(10),
            Entry::Row(11),
        ]
    );
    // Equipment order: Modify & Store -> Loadout/Equipment -> Weapon Presets -> Armory.
    let equipment: Vec<String> = (0..4).map(|r| m.row_view(r).label).collect();
    assert_eq!(
        equipment,
        vec!["Modify & Store", "Loadout", "Weapon Presets", "Armory"]
    );
    assert_eq!(subpage_target(&m, WEAPONS_PAGE, 0), Some(global_of_local(bench::PICK)));
    assert_eq!(subpage_target(&m, WEAPONS_PAGE, 1), Some(LOADOUT_PAGE));
    assert_eq!(subpage_target(&m, WEAPONS_PAGE, 2), Some(global_of_local(bench::SAVED)));
    assert_eq!(subpage_target(&m, WEAPONS_PAGE, 3), Some(ARMORY_PAGE));
    assert_eq!(subpage_target(&m, WEAPONS_PAGE, 11), Some(GORE_PAGE));
    // Enter opens the exact page named by each row and Back restores the row.
    for (row, target) in [
        (0, global_of_local(bench::PICK)),
        (1, LOADOUT_PAGE),
        (2, global_of_local(bench::SAVED)),
        (3, ARMORY_PAGE),
    ] {
        let mut nav = Menu::fake();
        nav.page = WEAPONS_PAGE;
        nav.row = row;
        nav.top = 0;
        let label = nav.row_view(row).label;
        nav.press(ENTER);
        assert_eq!(nav.page, target, "Enter on {label}");
        nav.press(BACK);
        assert_eq!(nav.page, WEAPONS_PAGE);
        assert_eq!(nav.row, row);
    }
    assert_eq!(m.index(4), OPT_BASE + OPT_ENDLESS_AMMO);
    assert_eq!(m.index(5), OPT_BASE + OPT_NO_RELOAD);
    assert_eq!(m.index(6), OPT_BASE + OPT_EXPLOSIVE_ROUNDS);
    assert_eq!(m.index(7), OPT_BASE + OPT_INCENDIARY_ROUNDS);
    assert_eq!(m.index(8), OPT_BASE + OPT_ONE_SHOT);
    assert_eq!(m.index(9), OPT_BASE + OPT_WARP_SHOT);
    assert_eq!(m.index(10), OPT_BASE + OPT_WEAPONS_ANYWHERE);
    assert_eq!(m.row_label(m.index(10)), "Weapons Anywhere");
    assert_eq!(m.value_at(m.index(10)), Some(0.0));
    assert!((0..m.count()).all(|r| m.index(r) != OPT_BASE + OPT_MELEE_BOOST));
    assert!(!OPT_LABELS.iter().any(|l| *l == "Damage Boost"));
    assert!(!OPT_KEYS.iter().any(|k| *k == "DamageBoost"));

    // Finish (tint) row: Left/Right cycle 0..=7 and wrap, Enter re-applies.
    m.page = LOADOUT_PAGE;
    m.row = 2;
    let finish = m.index(2);
    assert_eq!(finish, OPT_BASE + OPT_FINISH);
    assert_eq!(m.value_at(finish), Some(0.0));
    assert_eq!(choice_label(finish, 0.0), "Standard");
    m.press(LEFT);
    assert_eq!(m.value_at(finish), Some(7.0));
    assert_eq!(choice_label(finish, 7.0), "Midnight");
    assert!(m.tabs.weapons.ui_dirty);
    m.press(RIGHT);
    assert_eq!(m.value_at(finish), Some(0.0));
    m.press(RIGHT);
    assert_eq!(m.value_at(finish), Some(1.0));
    assert_eq!(choice_label(finish, 1.0), "Graphite");
    // Drop Weapon in Hand is now an available action row (preview).
    assert_eq!(opt_available(OPT_DROP_WEAPON, false), true);
    assert!(m.value_at(OPT_BASE + OPT_DROP_WEAPON).is_some());

    assert_eq!(decode_page_token("Weapons.Ammo"), None);
    assert_eq!(decode_page_token("Weapons.Damage"), None);
    assert_eq!(decode_page_token("Weapons.Tools"), None);
    assert_eq!(TAB.decode_row("Weapons", "DamageBoost"), None);
    assert_eq!(
        TAB.decode_row("Weapons", "OneShotTakedown"),
        Some(OPT_BASE + OPT_ONE_SHOT)
    );
}

#[test]
fn weapons_ini_round_trip() {
    let path = std::env::current_dir()
        .unwrap()
        .join(format!("target/test-weapons-{}.ini", std::process::id()));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let _ = std::fs::remove_file(&path);
    let mut m = Menu::fake();
    for (opt, value) in [
        (OPT_ENDLESS_AMMO, 1.0),
        (OPT_NO_RELOAD, 1.0),
        (OPT_EXPLOSIVE_ROUNDS, 1.0),
        (OPT_INCENDIARY_ROUNDS, 0.0),
        (OPT_ONE_SHOT, 1.0),
        (OPT_MELEE_BOOST, 0.0),
        (OPT_WARP_SHOT, 1.0),
        (OPT_WEAPONS_ANYWHERE, 1.0),
        (OPT_FINISH, 2.0),
    ] {
        m.tabs.weapons.set(opt, value);
    }
    // Action rows are not saved and must not dirty the section.
    m.tabs.weapons.set(OPT_REFILL_AMMO, 9.0);
    m.tabs.weapons.dirty &= !(1u32 << OPT_REFILL_AMMO);
    crate::ini::update(&path, |s| patch_ini(&m.tabs.weapons, s)).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("[Weapons]"), "{text}");
    assert!(!text.contains("MaxAmmo"), "{text}");
    assert!(!text.contains("DamageBoost"), "{text}");
    assert!(text.contains("OneShotTakedown = true"), "{text}");
    assert!(text.contains("WarpShot = true"), "{text}");
    assert!(text.contains("WeaponsAnywhere = true"), "{text}");
    assert!(text.contains("IncendiaryRounds = false"), "{text}");
    assert!(text.contains("Finish = 2"), "{text}");
    assert!(!text.contains("RefillAmmo"), "{text}");
    assert!(!text.contains("KitOut"), "{text}");

    let mut loaded = Menu::fake();
    load(&mut loaded, &path);
    assert_eq!(loaded.tabs.weapons.values[OPT_ENDLESS_AMMO], 1.0);
    assert_eq!(loaded.tabs.weapons.values[OPT_NO_RELOAD], 1.0);
    assert_eq!(loaded.tabs.weapons.values[OPT_EXPLOSIVE_ROUNDS], 1.0);
    assert_eq!(loaded.tabs.weapons.values[OPT_INCENDIARY_ROUNDS], 0.0);
    assert_eq!(loaded.tabs.weapons.values[OPT_ONE_SHOT], 1.0);
    assert_eq!(loaded.tabs.weapons.values[OPT_WARP_SHOT], 1.0);
    assert_eq!(loaded.tabs.weapons.values[OPT_WEAPONS_ANYWHERE], 1.0);
    assert_eq!(loaded.tabs.weapons.values[OPT_FINISH], 2.0);
    assert_eq!(loaded.tabs.weapons.dirty, 0);
    assert_eq!(loaded.tabs.weapons.values[OPT_REFILL_AMMO], 0.0);

    // Old DamageBoost is ignored on load and dropped on save; Finish clamps.
    crate::ini::update(&path, |s| {
        crate::ini::patch(s, "Weapons", "MaxAmmo", "true");
        crate::ini::patch(s, "Weapons", "DamageBoost", "99");
        crate::ini::patch(s, "Weapons", "Finish", "42");
    })
    .unwrap();
    load(&mut loaded, &path);
    assert_eq!(loaded.tabs.weapons.values[OPT_FINISH], 7.0);
    assert!(loaded.tabs.weapons.ui_dirty);
    let mut legacy = "[Weapons]\nMaxAmmo = true\nDamageBoost = 99\n[Other]\nMaxAmmo = keep\nDamageBoost = keep\n".to_string();
    patch_ini(&loaded.tabs.weapons, &mut legacy);
    assert_eq!(
        legacy,
        "[Weapons]\n[Other]\nMaxAmmo = keep\nDamageBoost = keep\n"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn reopen_keeps_weapons_page_row_scroll_and_nav_stack() {
    let mut m = Menu::fake();
    m.row = m.home_index("Weapons");
    m.press(ENTER);
    assert_eq!(m.page, WEAPONS_PAGE);
    m.row = 3; // Armory is now the fourth Equipment row.
    m.press(ENTER);
    assert_eq!(m.page, ARMORY_PAGE);
    m.row = 2; // Categories start after Fully Kitted and Auto Suppressor.
    m.press(ENTER);
    assert_eq!(m.page, CATEGORY_BASE);
    m.row = 2;
    m.top = 1;
    m.press(DOWN);
    m.row = 3;
    // Closing and reopening the menu only re-clamps; page, row, scroll and
    // the back-navigation stack stay intact.
    m.prepare_open();
    assert_eq!(m.page, CATEGORY_BASE);
    assert_eq!(m.row, 3);
    assert!(m.top <= m.row && m.top + 7 >= m.row);
    assert_eq!(m.nav.len(), 2);
    // Back walks the preserved stack: Handguns -> Armory -> Weapons -> Home.
    m.press(BACK);
    assert_eq!(m.page, ARMORY_PAGE);
    assert_eq!(m.row, 2);
    assert!(m.nav.len() == 1);
    m.prepare_open();
    m.press(BACK);
    assert_eq!(m.page, WEAPONS_PAGE);
    m.press(BACK);
    assert_eq!(m.page, HOME_PAGE);
    assert_eq!(m.row, m.home_index("Weapons"));
    // Out-of-range remembered weapons row/top clamp on reopen.
    m.page = LOADOUT_PAGE;
    m.row = 999;
    m.top = 999;
    m.prepare_open();
    assert_eq!(m.row, 6);
    assert!(m.top <= m.row && m.top + 7 >= m.row);
}

#[test]
fn favorites_work_for_new_pages_and_rows() {
    let mut m = Menu::fake();
    m.row = m.home_index("Weapons");
    assert_eq!(m.fav_target_at(m.row), Some(Fav::Page(WEAPONS_PAGE)));
    m.press(FAV);
    assert!(m.is_favorited(Fav::Page(WEAPONS_PAGE)));
    m.press(ENTER);
    assert_eq!(m.page, WEAPONS_PAGE);
    m.row = 3; // Armory
    m.press(FAV);
    assert!(m.is_favorited(Fav::Page(ARMORY_PAGE)));
    m.press(ENTER);
    assert_eq!(m.page, ARMORY_PAGE);
    assert_eq!(m.fav_target_at(0), Some(Fav::Row(OPT_BASE + OPT_FULLY_KITTED)));
    assert_eq!(m.fav_target_at(1), Some(Fav::Row(OPT_BASE + OPT_AUTO_SUPPRESSOR)));
    assert_eq!(m.fav_target_at(2), Some(Fav::Page(CATEGORY_BASE)));
    m.row = 2;
    m.press(FAV); // Handguns category page
    assert!(m.is_favorited(Fav::Page(CATEGORY_BASE)));
    m.row = 0;
    m.press(FAV); // Fully Kitted
    m.row = 1;
    m.press(FAV); // Auto Suppressor
    assert_eq!(
        m.favorites,
        vec![
            Fav::Page(WEAPONS_PAGE),
            Fav::Page(ARMORY_PAGE),
            Fav::Page(CATEGORY_BASE),
            Fav::Row(OPT_BASE + OPT_FULLY_KITTED),
            Fav::Row(OPT_BASE + OPT_AUTO_SUPPRESSOR),
        ]
    );
    // Back returns to the parent page through the navigation stack.
    m.press(BACK);
    assert_eq!(m.page, WEAPONS_PAGE);
    m.press(BACK);
    assert_eq!(m.page, 0);
    assert_eq!(m.row, m.home_index("Weapons"));

    // Encode/decode round-trips every new kind of token.
    let mut all = m.favorites.clone();
    all.push(Fav::Page(CATEGORY_BASE + 2));
    all.push(Fav::Page(LOADOUT_PAGE));
    let encoded = crate::menu::encode_favorites(&all);
    assert!(encoded.contains("page:Armory.Rifles"));
    assert_eq!(crate::menu::decode_favorites(&format!("row:Weapons.MaxAmmo,{encoded}")), all);
    assert_eq!(crate::menu::decode_favorites(&encoded), all);
    // Removed rows/pages disappear without crashing; surviving tokens still resolve.
    let old = "row:Weapons.DamageBoost,page:Weapons.Ammo,page:Weapons.Damage,page:Weapons.Tools,row:Weapons.OneShotTakedown";
    assert_eq!(
        crate::menu::decode_favorites(old),
        vec![Fav::Row(OPT_BASE + OPT_ONE_SHOT)]
    );

    // Favorites page toggles available new rows and ignores unavailable ones.
    let mut f = Menu::fake();
    f.favorites = vec![
        Fav::Page(ARMORY_PAGE),
        Fav::Row(OPT_BASE + OPT_ENDLESS_AMMO),
        Fav::Row(OPT_BASE + OPT_FULLY_KITTED),
    ];
    f.page = FAV_PAGE;
    f.row = 1;
    f.press(ENTER);
    assert_eq!(f.value_at(OPT_BASE + OPT_ENDLESS_AMMO), Some(1.0));
    f.press(ENTER);
    assert_eq!(f.value_at(OPT_BASE + OPT_ENDLESS_AMMO), Some(0.0));
    f.row = 2;
    f.press(ENTER);
    assert_eq!(f.value_at(OPT_BASE + OPT_FULLY_KITTED), Some(1.0));
    assert_eq!(f.page_name(), "Favorites");
    // Opening a favorited weapons page returns to Favorites on Back.
    f.row = 0;
    f.press(ENTER);
    assert_eq!(f.page, ARMORY_PAGE);
    f.press(BACK);
    assert_eq!(f.page, FAV_PAGE);
}

#[test]
fn weapon_table_entries_are_valid() {
    // Every weapon in the table has a category and a unique hash.
    let mut hashes = HashSet::new();
    let mut keys = HashSet::new();
    for w in data::WEAPONS {
        assert_ne!(w.hash, 0);
        assert!(hashes.insert(w.hash), "duplicate weapon hash 0x{:08X}", w.hash);
        assert!(!w.name.trim().is_empty());
        assert!(CATEGORIES.iter().any(|c| c.id == w.category));
        assert!(!w.key.is_empty());
        assert!(keys.insert(w.key), "duplicate weapon key {}", w.key);
        for &a in w.attachments {
            assert!(a < data::COMPONENTS.len());
        }
    }
    // The eight required categories exist in the specified order.
    assert_eq!(
        CATEGORIES.iter().map(|c| c.name).collect::<Vec<_>>(),
        vec![
            "Handguns", "SMGs", "Rifles", "Shotguns", "Marksman", "Heavy", "Throwables",
            "Melee"
        ]
    );
    // Option keys are unique and pages line up with their rows.
    let option_keys: HashSet<&str> = OPT_KEYS.iter().copied().collect();
    assert_eq!(option_keys.len(), OPT_COUNT);
    let mut m = Menu::fake();
    for (i, c) in CATEGORIES.iter().enumerate() {
        m.page = CATEGORY_BASE + i;
        assert_eq!(page_name(m.page), Some(c.name));
        assert_eq!(decode_page_token(page_token(m.page).unwrap()), Some(m.page));
        assert!(m.count() >= 1);
    }
    // Table sizes per category.
    let counts: Vec<usize> = CATEGORIES
        .iter()
        .map(|c| data::weapons_in(c.id).len())
        .collect();
    assert_eq!(counts, vec![14, 8, 12, 12, 5, 7, 4, 33]);
    assert_eq!(data::WEAPONS.len(), 95);
    // Category page rows map to real weapon rows and can be favorited.
    m.page = CATEGORY_BASE;
    m.row = 0;
    let idx = m.index(0);
    assert_eq!(idx, WEAPON_BASE + data::weapons_in(data::Category::Handguns)[0]);
    assert_eq!(m.value_at(idx), Some(0.0));
    assert_eq!(m.fav_target_at(0), Some(Fav::Row(idx)));
    assert_eq!(m.row_label(idx), "Duke 1922");
    // Every placeable placeholder case is handled safely.
    assert_eq!(m.value_at(PLACEHOLDER_INDEX), None);
    assert_eq!(m.row_label(PLACEHOLDER_INDEX), "No weapons confirmed");
    // Home status reflects the weapons switches.
    m.page = 0;
    m.tabs.weapons.values[OPT_WARP_SHOT] = 1.0;
    assert_eq!(m.status(m.home_index("Weapons")), Some(true));
    m.tabs.weapons.values[OPT_WARP_SHOT] = 0.0;
    assert_eq!(m.status(m.home_index("Weapons")), Some(false));
}

#[test]
fn weapon_preview_card_keeps_frame_without_picture() {
    let missing = 0x7F02_43FEu32; // Standard Pistol (no picture in the pak)
    crate::thumbs::cache::remove_override(missing as u64);
    let mut m = Menu::fake();
    m.page = CATEGORY_BASE;
    m.row = 5;
    let placeholder = crate::tabs::preview_card(&m).expect("card without picture");
    assert_eq!(placeholder.image_key, None);
    let h_no_thumb = crate::ui::height(&m);

    let jpg = crate::thumbs::wic::generate_sample_thumb_jpeg().unwrap();
    crate::thumbs::cache::set_override(missing as u64, jpg);
    let card = crate::tabs::preview_card(&m).expect("card with picture");
    assert_eq!(card.image_key, Some(missing as u64));
    assert_eq!(card.title, "Standard Pistol");
    assert_eq!(card.subtitle, "Handguns");
    assert_eq!(card.action, "EQUIP");
    assert_eq!(card, PreviewCard { image_key: card.image_key, ..placeholder });
    assert_eq!(crate::ui::height(&m), h_no_thumb);
    crate::thumbs::cache::remove_override(missing as u64);
}

#[test]
fn attachment_choices_follow_readback_and_keep_page_favorites() {
    let mut m = Menu::fake();
    m.page = LAST_WEAPONS_PAGE;
    m.live = true;
    m.tabs.weapons.held = View { hash: 0x5875B5DC, bits: 0 };
    for (bits, expected) in [(0, "None"), (1, "Deever Tech Suppressor"), (2, "Aftermath Suppressor"), (4, "None")] {
        m.tabs.weapons.held.bits = bits;
        let view = TAB.row_view(&m, LOCAL_ATTACHMENTS, 0);
        assert_eq!(view.label, "Suppressor");
        assert!(matches!(view.widget, Widget::Choice { text } if text == expected));
        assert_eq!(m.fav_target_at(0), Some(Fav::Page(LAST_WEAPONS_PAGE + 1)));
    }
    m.tabs.weapons.held = View::default();
    assert!(matches!(TAB.row_view(&m, LOCAL_ATTACHMENTS, 0).widget, Widget::EmptyHint));
}

#[test]
fn grip_names_match_preview_and_keep_saved_page() {
    assert_eq!(decode_local_page_token("Weapons.Attachments.Grip"), Some(LOCAL_ATTACH_GROUP_BASE + 4));
    let weapon = WEAPONS.iter().find(|w| w.hash == 0x298D4E30).unwrap();
    let v = View { hash: weapon.hash, bits: 0 };
    for (slot, label, badge) in [(data::FOREGRIP, "Foregrip", "FG"), (data::PISTOL_GRIP, "Pistol Grip", "PG")] {
        let row = attachment_rows(v).into_iter().find(|r| r.slot == slot).unwrap();
        assert_eq!(row.label(), label);
        assert_eq!(data::slot_label(row.group, slot, 0), label);
        let (preview, _) = crate::weapons::preview::compose(
            weapon, "Rifles", v, Some((row.group, slot)), None, None, |_, key| Some(key),
        );
        assert!(preview.slots.iter().any(|s| s.focused && s.slot == label));
        assert!(preview.badges.iter().any(|b| b.focused && b.icon_key.is_none() && b.fallback == badge));
    }
}

#[test]
fn attachment_cycles_wrap_by_mount_in_list_order() {
    for w in WEAPONS {
        let mut v = View { hash: w.hash, bits: 0 };
        let rows = attachment_rows(v);
        assert!(rows.windows(2).all(|pair| pair[0].group <= pair[1].group));
        let mut seen = HashSet::new();
        for row in rows {
            let mut ids = Vec::new();
            for (p, &idx) in w.attachments.iter().enumerate() {
                let c = &data::COMPONENTS[idx];
                if c.slot == row.slot && data::group_of(c) == row.group {
                    assert!(seen.insert(p));
                    ids.push((c.hash, 1u64 << p));
                }
            }
            let stock = data::stock_part(w.hash, row.slot);
            if !ids.iter().any(|&(h, _)| h == stock) {
                ids.insert(0, (0, 0));
            }
            let n = ids.len();
            for (i, &(current, bits)) in ids.iter().enumerate() {
                v.bits = bits;
                for (right, next) in [(true, (i + 1) % n), (false, (i + n - 1) % n)] {
                    let action = row.cycle(v, right);
                    if n == 1 {
                        assert!(action.is_none());
                    } else {
                        assert!(matches!(action, Some(Attach::Cycle { from, to, .. })
                            if from == current && to == ids[next].0), "{}", w.name);
                    }
                }
            }
        }
        assert_eq!(seen.len(), w.attachments.len());
    }
}

#[test]
fn duke_cycles_and_picks_plan_the_same_rail_and_pistol_guard() {
    let hash = 0x298D4E30;
    let stock: Vec<_> = data::STOCKS.iter().filter(|p| p.0 == hash)
        .map(|&(_, slot, part)| (slot, part)).collect();
    let mut count = 0;
    for &i in (View { hash, bits: 0 }).choices() {
        let c = &data::COMPONENTS[i];
        if !matches!(c.slot, 0x3D546D27 | 0x7E1B9DF0) {
            continue;
        }
        let cycle = Attach::Cycle {
            group: data::group_of(c), slot: c.slot, from: 0, to: c.hash, right: true,
        };
        let direct = attachments::simulate(hash, &stock, Attach::Toggle(c.hash)).unwrap();
        assert_eq!(attachments::simulate(hash, &stock, cycle).unwrap(), direct);
        let (fitted, required, _) = direct;
        assert_eq!(required, [0x2910C2CC]);
        assert!(fitted.contains(&(0xFD5AC13D, 0x2910C2CC)));
        assert!(fitted.contains(&(c.slot, c.hash)));
        assert!(fitted.contains(&(0xCFBC19DC, 0xBFFA971C)));
        let barrel = Attach::Cycle {
            group: 6, slot: 0x31CD13B0, from: 0x276D19EB, to: 0x0D9EE64F, right: true,
        };
        let (short, required, removed) = attachments::simulate(hash, &fitted, barrel).unwrap();
        assert_eq!(required, [0x390B62C5]);
        assert!(short.contains(&(0xFD5AC13D, 0x390B62C5)));
        assert!(short.contains(&(0x31CD13B0, 0x0D9EE64F)));
        assert_eq!(removed, [c.hash]);
        count += 1;
    }
    assert_eq!(count, 7);
}

#[test]
fn duke_compatible_guard_is_preserved_and_incompatible_replacement_prunes_children() {
    let hash = 0x298D4E30;
    for guard in [0x2910C2CC, 0x4482F9B0, 0x2F384F1F] {
        let mut live = vec![(0xFD5AC13D, guard)];
        for part in [0x9308FFA4, 0x8D265C55] {
            let (after, required, _) = attachments::simulate(hash, &live, Attach::Toggle(part)).unwrap();
            assert!(required.is_empty());
            assert!(after.contains(&(0xFD5AC13D, guard)));
            live = after;
        }
        let (_, _, removed) = attachments::simulate(hash, &live, Attach::Toggle(0xD4AFB193)).unwrap();
        assert_eq!(removed.len(), 2);
    }
}

#[test]
fn finish_presets_round_trip_only_allowed_channels_and_leave_parts_alone() {
    use crate::weapons::finish_meta as meta;
    for &(hash, mask) in meta::WEAPON_FINISHES {
        let original = vec![(0x31CD13B0, 0x276D19EB), (0xFD5AC13D, 0xD4AFB193)];
        let mut live = original.clone();
        for index in (1..FINISH_NAMES.len()).chain([0]) {
            let (after, _, _) = attachments::simulate(hash, &live, Attach::Finish(index)).unwrap();
            assert_eq!(meta::readback(hash, &after), Some(index));
            assert!(original.iter().all(|p| after.contains(p)));
            assert_eq!(meta::components(hash, index).count(), (mask & 15).count_ones() as usize * 2);
            live = after;
        }
        assert_eq!(live, original);
    }
    assert!(attachments::simulate(0, &vec![], Attach::Finish(1)).is_none());
    assert_eq!(meta::readback(0x298D4E30, &[(0x8D61D81B, 0x5FDA3A1E)]), None);
    assert_eq!(choice_label(OPT_BASE + OPT_FINISH, -1.0), "Custom");
}

#[test]
fn duke_pistol_and_long_barrels_pair_with_exclusive_handguards() {
    let hash = 0x298D4E30;
    let stock: Vec<_> = data::STOCKS.iter().filter(|p| p.0 == hash)
        .map(|&(_, slot, part)| (slot, part)).collect();
    let (with_grip, required, _) = attachments::simulate(hash, &stock, Attach::Toggle(0x9308FFA4)).unwrap();
    assert_eq!(required, [0x2910C2CC]);
    assert!(with_grip.contains(&(0xFD5AC13D, 0x2910C2CC)));
    assert!(with_grip.contains(&(0x3D546D27, 0x9308FFA4)));

    let (pistol, required, removed) = attachments::simulate(hash, &with_grip, Attach::Toggle(0x0D9EE64F)).unwrap();
    assert_eq!(required, [0x390B62C5]);
    assert!(pistol.contains(&(0x31CD13B0, 0x0D9EE64F)));
    assert!(pistol.contains(&(0xFD5AC13D, 0x390B62C5)));
    assert!(!pistol.iter().any(|p| p.0 == 0x3D546D27));
    assert_eq!(removed, [0x9308FFA4]);

    let (long, required, _) = attachments::simulate(hash, &pistol, Attach::Toggle(0xDBB90284)).unwrap();
    assert_eq!(required, [0x8A8D1D4B]);
    assert!(long.contains(&(0x31CD13B0, 0xDBB90284)));
    assert!(long.contains(&(0xFD5AC13D, 0x8A8D1D4B)));

    let (standard, required, removed) = attachments::simulate(hash, &long, Attach::Toggle(0x276D19EB)).unwrap();
    assert!(required.is_empty());
    assert!(standard.contains(&(0x31CD13B0, 0x276D19EB)));
    assert!(standard.contains(&(0xFD5AC13D, 0xD4AFB193)));
    assert_eq!(removed, [0x8A8D1D4B]);

    let (pistol_guard, required, _) = attachments::simulate(hash, &stock, Attach::Toggle(0x390B62C5)).unwrap();
    assert_eq!(required, [0x0D9EE64F]);
    assert!(pistol_guard.contains(&(0x31CD13B0, 0x0D9EE64F)));
    let (military_guard, required, _) = attachments::simulate(hash, &stock, Attach::Toggle(0x8A8D1D4B)).unwrap();
    assert_eq!(required, [0xDBB90284]);
    assert!(military_guard.contains(&(0x31CD13B0, 0xDBB90284)));
}

#[test]
fn attachment_build_preview_tracks_fitted_parts_and_focused_slot() {
    let mut m = Menu::fake();
    m.live = true;
    m.page = LAST_WEAPONS_PAGE;
    m.row = 0;

    // No weapon held -> no preview panel.
    m.tabs.weapons.held = View::default();
    assert!(crate::tabs::build_preview(&m).is_none());

    // Hold Klose K17 with no custom attachments -> Stock subtitle, Suppressor focused.
    let klose = 0x5875_B5DCu32;
    m.tabs.weapons.held = View { hash: klose, bits: 0 };
    let p0 = crate::tabs::build_preview(&m).expect("build preview for held Klose K17");
    assert_eq!(p0.title, "Klose K17");
    assert_eq!(p0.subtitle, "Handguns  ·  Stock");
    assert!(p0.badges.iter().any(|b| b.focused && !b.active));
    assert!(p0.slots.iter().any(|s| s.focused && s.slot == "Suppressor" && s.value == "None"));

    // Fit suppressor (bit 0) -> updates immediately to 1 Fitted, badge active, value set.
    m.tabs.weapons.held.bits = 1;
    let p1 = crate::tabs::build_preview(&m).expect("updated build preview");
    assert_eq!(p1.subtitle, "Handguns  ·  1 Fitted");
    assert!(p1.badges.iter().any(|b| b.focused && b.active));
    assert!(p1.slots.iter().any(|s| s.focused && s.fitted && s.value == "Deever Tech Suppressor"));

    // Group sub-page (Optic) highlights the Optic slot and keeps suppressor fitted.
    m.page = WEAPONS_PAGE + LOCAL_ATTACH_GROUP_BASE + 2;
    m.row = 0;
    let pg = crate::tabs::build_preview(&m).expect("group page build preview");
    assert!(pg.slots.iter().any(|s| s.focused && s.slot == "Optic"));
    assert!(pg.slots.iter().any(|s| !s.focused && s.fitted && s.slot == "Suppressor"));

    // Non-attachment pages (e.g. Loadout) do not show the build preview.
    m.page = LOADOUT_PAGE;
    assert!(crate::tabs::build_preview(&m).is_none());
}

#[test]
fn gore_page_rows_widgets_navigation_and_defaults() {
    let mut m = Menu::fake();
    m.page = WEAPONS_PAGE;
    m.row = WEAPONS_GORE_ROW;
    let link = m.row_view(WEAPONS_GORE_ROW);
    assert_eq!(link.label, "Gore");
    assert!(matches!(link.widget, Widget::Link));
    m.press(ENTER);
    assert_eq!(m.page, GORE_PAGE);
    assert_eq!(m.page_name(), "Gore");
    assert_eq!(page_token(GORE_PAGE), Some("Weapons.Gore"));
    assert_eq!(decode_page_token("Weapons.Gore"), Some(GORE_PAGE));
    assert_eq!(m.count(), GORE_ROW_COUNT);
    let labels: Vec<String> = (0..GORE_ROW_COUNT).map(|r| m.row_view(r).label).collect();
    assert_eq!(labels, GORE_LABELS.to_vec());
    let views: Vec<Widget> = (0..GORE_ROW_COUNT).map(|r| m.row_view(r).widget).collect();
    assert!(matches!(&views[GORE_MASTER], Widget::Switch { on: false }));
    assert!(matches!(&views[GORE_EXPLOSIONS], Widget::Switch { on: true }));
    assert!(matches!(&views[GORE_VEHICLES], Widget::Switch { on: true }));
    assert!(matches!(&views[GORE_GUNSHOTS], Widget::Switch { on: true }));
    assert!(matches!(&views[GORE_GUNSHOT_CHANCE], Widget::Slider { text, .. } if text == "0%"));
    assert!(matches!(&views[GORE_FULL_LIMBS], Widget::Switch { on: true }));
    assert!(matches!(&views[GORE_POST_MORTEM], Widget::Switch { on: true }));
    assert!(matches!(&views[GORE_THRESHOLD], Widget::Slider { text, .. } if text == "50%"));
    assert!(matches!(&views[GORE_SURVIVE], Widget::Slider { text, .. } if text == "100%"));
    assert!(matches!(&views[GORE_PROTECT], Widget::Switch { on: true }));
    assert!(matches!(&views[GORE_BLOOD], Widget::Switch { on: true }));
    assert!(matches!(&views[GORE_KILLCAM], Widget::Choice { text } if text == "Off"));
    assert!(matches!(&views[GORE_SLOWMO], Widget::Slider { text, .. } if text == "15%"));
    assert!(matches!(&views[GORE_COOLDOWN], Widget::Slider { text, .. } if text == "2 s"));
    assert_eq!(m.tabs.weapons.gore, crate::gore::Config::DEFAULT);
    assert!(!TAB.dirty(&m));
    assert!(!TAB.needs_fiber(&m));

    // Master switch defaults off and becomes dirty when toggled.
    assert_eq!(TAB.value_at(&m, GORE_BASE + GORE_MASTER), Some(0.0));
    m.row = GORE_MASTER;
    m.press(ENTER);
    assert!(m.tabs.weapons.gore.enabled);
    assert!(TAB.dirty(&m));
    assert_eq!(TAB.value_at(&m, GORE_BASE + GORE_MASTER), Some(1.0));
    assert!(matches!(m.row_view(GORE_MASTER).widget, Widget::Switch { on: true }));
    assert!(TAB.needs_fiber(&m));
    assert_eq!(crate::gore::current_config().enabled, true);

    // Kill cam choice cycles Off -> Slow Motion -> Cinematic -> Off.
    m.row = GORE_KILLCAM;
    m.press(RIGHT);
    assert!(matches!(&m.row_view(GORE_KILLCAM).widget, Widget::Choice { text } if text == "Slow Motion"));
    m.press(RIGHT);
    assert!(matches!(&m.row_view(GORE_KILLCAM).widget, Widget::Choice { text } if text == "Cinematic"));
    m.press(RIGHT);
    assert!(matches!(&m.row_view(GORE_KILLCAM).widget, Widget::Choice { text } if text == "Off"));
    m.press(LEFT);
    assert!(matches!(&m.row_view(GORE_KILLCAM).widget, Widget::Choice { text } if text == "Cinematic"));

    // Full Limbs and Post-Mortem Cuts switches toggle off and on.
    m.row = GORE_FULL_LIMBS;
    m.press(ENTER);
    assert!(!m.tabs.weapons.gore.full_limbs);
    m.press(ENTER);
    assert!(m.tabs.weapons.gore.full_limbs);
    m.row = GORE_POST_MORTEM;
    m.press(LEFT);
    assert!(!m.tabs.weapons.gore.post_mortem);
    m.press(RIGHT);
    assert!(m.tabs.weapons.gore.post_mortem);

    // Sliders step and clamp.
    m.row = GORE_GUNSHOT_CHANCE;
    m.press(RIGHT);
    assert_eq!(m.tabs.weapons.gore.gunshot_chance_pct, 5);
    for _ in 0..30 {
        m.press(RIGHT);
    }
    assert_eq!(m.tabs.weapons.gore.gunshot_chance_pct, crate::gore::GUNSHOT_CHANCE_MAX);
    for _ in 0..30 {
        m.press(LEFT);
    }
    assert_eq!(m.tabs.weapons.gore.gunshot_chance_pct, crate::gore::GUNSHOT_CHANCE_MIN);
    m.row = GORE_THRESHOLD;
    m.press(RIGHT);
    assert_eq!(m.tabs.weapons.gore.threshold_pct, 55);
    m.press(LEFT);
    m.press(LEFT);
    assert_eq!(m.tabs.weapons.gore.threshold_pct, 45);
    for _ in 0..30 {
        m.press(LEFT);
    }
    assert_eq!(m.tabs.weapons.gore.threshold_pct, crate::gore::THRESHOLD_MIN);
    for _ in 0..40 {
        m.press(RIGHT);
    }
    assert_eq!(m.tabs.weapons.gore.threshold_pct, crate::gore::THRESHOLD_MAX);
    m.row = GORE_SLOWMO;
    for _ in 0..20 {
        m.press(RIGHT);
    }
    assert_eq!(m.tabs.weapons.gore.slowmo_pct, crate::gore::SLOWMO_MAX);
    m.row = GORE_COOLDOWN;
    m.press(LEFT);
    assert_eq!(m.tabs.weapons.gore.cooldown_secs, 1);
    for _ in 0..20 {
        m.press(LEFT);
    }
    assert_eq!(m.tabs.weapons.gore.cooldown_secs, crate::gore::COOLDOWN_MIN);

    // Favorite rows and page tokens round-trip.
    for row in 0..GORE_ROW_COUNT {
        let id = GORE_BASE + row;
        assert!(TAB.owns_row(id));
        assert_eq!(TAB.row_label(id), Some(GORE_LABELS[row]));
        let token = Fav::Row(id).encode().unwrap();
        assert_eq!(token, format!("row:Weapons.{}", GORE_KEYS[row]));
        assert_eq!(Fav::decode(&token), Some(Fav::Row(id)));
        assert_eq!(m.fav_target_at(row), Some(Fav::Row(id)));
    }
    assert_eq!(Fav::Page(GORE_PAGE).encode().as_deref(), Some("page:Weapons.Gore"));
    assert_eq!(Fav::decode("page:Weapons.Gore"), Some(Fav::Page(GORE_PAGE)));

    // Back returns to the Gore link row.
    m.row = 0;
    m.press(BACK);
    assert_eq!((m.page, m.row), (WEAPONS_PAGE, WEAPONS_GORE_ROW));
}

#[test]
fn gore_ini_round_trip_and_reset() {
    let path = std::env::current_dir()
        .unwrap()
        .join(format!("target/test-gore-{}.ini", std::process::id()));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let _ = std::fs::remove_file(&path);
    let mut m = Menu::fake();
    m.tabs.weapons.gore = crate::gore::Config {
        enabled: true,
        explosions: false,
        vehicles: true,
        gunshots: false,
        gunshot_chance_pct: 35,
        full_limbs: false,
        post_mortem: false,
        threshold_pct: 65,
        survive_hand_foot_pct: 30,
        protect_story: false,
        blood_pools: false,
        kill_cam: crate::gore::KillCam::Cinematic,
        slowmo_pct: 25,
        cooldown_secs: 7,
    };
    m.tabs.weapons.gore_dirty = true;
    assert!(TAB.dirty(&m));
    let mut text = String::new();
    TAB.save(&m, &mut text);
    assert!(text.contains("[Weapons]"), "{text}");
    assert!(text.contains("GoreEnabled = true"), "{text}");
    assert!(text.contains("GoreExplosions = false"), "{text}");
    assert!(text.contains("GoreVehicles = true"), "{text}");
    assert!(text.contains("GoreGunshots = false"), "{text}");
    assert!(text.contains("GoreGunshotChance = 35"), "{text}");
    assert!(text.contains("GoreFullLimbs = false"), "{text}");
    assert!(text.contains("GorePostMortem = false"), "{text}");
    assert!(text.contains("GoreDamageThreshold = 65"), "{text}");
    assert!(text.contains("GoreSurviveHandFoot = 30"), "{text}");
    assert!(text.contains("GoreProtectStory = false"), "{text}");
    assert!(text.contains("GoreBloodPools = false"), "{text}");
    assert!(text.contains("GoreKillCam = 2"), "{text}");
    assert!(text.contains("GoreKillCamSpeed = 25"), "{text}");
    assert!(text.contains("GoreKillCamCooldown = 7"), "{text}");
    std::fs::write(&path, &text).unwrap();

    let mut loaded = Menu::fake();
    load(&mut loaded, &path);
    assert_eq!(loaded.tabs.weapons.gore, m.tabs.weapons.gore);
    assert_eq!(loaded.tabs.weapons.gore_dirty, false);
    assert!(!TAB.dirty(&loaded));
    assert_eq!(crate::gore::current_config(), m.tabs.weapons.gore);

    // Clamping and defaults: missing keys stay default, bad values keep defaults.
    std::fs::write(
        &path,
        "[Weapons]\nGoreEnabled = true\nGoreGunshotChance = 999\nGoreFullLimbs = false\nGorePostMortem = false\nGoreDamageThreshold = 999\nGoreKillCam = 9\nGoreKillCamSpeed = 1\n",
    )
    .unwrap();
    let mut partial = Menu::fake();
    load(&mut partial, &path);
    assert!(partial.tabs.weapons.gore.enabled);
    assert_eq!(partial.tabs.weapons.gore.gunshot_chance_pct, crate::gore::GUNSHOT_CHANCE_MAX);
    assert!(!partial.tabs.weapons.gore.full_limbs);
    assert!(!partial.tabs.weapons.gore.post_mortem);
    assert_eq!(partial.tabs.weapons.gore.threshold_pct, crate::gore::THRESHOLD_MAX);
    assert_eq!(partial.tabs.weapons.gore.kill_cam, crate::gore::KillCam::Off);
    assert_eq!(partial.tabs.weapons.gore.slowmo_pct, crate::gore::SLOWMO_MIN);
    assert_eq!(partial.tabs.weapons.gore.protect_story, true);

    // Reset restores every gore row to default and clears the dirty flag.
    m.page = GORE_PAGE;
    TAB.reset_defaults(&mut m);
    assert_eq!(m.tabs.weapons.gore, crate::gore::Config::DEFAULT);
    assert_eq!(m.tabs.weapons.gore_dirty, false);
    assert_eq!(crate::gore::current_config(), crate::gore::Config::DEFAULT);
    assert!(!TAB.needs_fiber(&m));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn attachment_build_preview_banner_does_not_overlap_menu_rows() {
    let mut m = Menu::fake();
    m.page = LAST_WEAPONS_PAGE;
    m.row = 0;
    let layers = crate::ui::scene(&m, "F2");
    let banner = layers.iter().find(|l| l.id == 6).expect("build preview banner layer");
    let marker = layers.iter().find(|l| l.id == 1).expect("row focus marker layer");
    assert_eq!(banner.h, crate::ui::BUILD_BANNER_H);
    assert!(
        marker.y >= banner.y + banner.h,
        "first row marker (y={}) must sit below build banner (bottom={})",
        marker.y,
        banner.y + banner.h
    );
}

#[test]
fn weapons_scroll_windows_fill_the_fixed_panel() {
    use crate::core::ui::{height, FOOTER_H, ROW, START_Y};
    use crate::menu::{visible_entries, page_rows, HEADER_H};
    let mut m = Menu::fake();
    m.page = WEAPONS_PAGE;
    let panel = height(&m);
    for top in 0..=m.count() - page_rows(&m) {
        m.top = top;
        m.row = top + page_rows(&m) - 1;
        let entries = visible_entries(&m);
        let mut rows = vec![];
        let mut used = START_Y + FOOTER_H;
        for entry in entries {
            match entry {
                Entry::Header(_) => used += HEADER_H,
                Entry::Row(r) => {
                    rows.push(r);
                    used += ROW;
                }
            }
        }
        assert_eq!(rows, (top..top + page_rows(&m)).collect::<Vec<_>>());
        assert_eq!(height(&m), panel);
        assert_eq!(used, panel, "scroll offset {top}");
    }
    // The panel height is exactly two headers plus the eight visible rows, and
    // every reachable scroll window keeps visible entries filling that height.
    assert_eq!(panel, START_Y + 2. * HEADER_H + 8. * ROW + FOOTER_H);
    m.top = m.count() - 1;
    m.row = m.count() - 1;
    assert_eq!(height(&m), panel);
}
