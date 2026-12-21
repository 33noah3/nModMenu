use super::*;
use crate::keys::{BACK, DOWN, ENTER, FAV, LEFT, RIGHT, UP};
use crate::menu::{Fav, HOME_PAGE, Menu, FAV_PAGE};
use std::collections::HashSet;

#[test]
fn category_flip_wraps_with_left_right() {
    let mut m = Menu::fake();
    m.page = CATEGORY_BASE;
    assert_eq!(m.page_name(), "Handguns");
    assert_eq!(m.count(), 14);
    m.press(RIGHT);
    assert_eq!(m.page, CATEGORY_BASE + 1);
    assert_eq!(m.page_name(), "SMGs");
    assert_eq!(m.count(), 8);
    m.press(RIGHT);
    assert_eq!(m.page, CATEGORY_BASE + 2);
    m.press(RIGHT);
    assert_eq!(m.page, CATEGORY_BASE + 3);
    m.press(RIGHT);
    assert_eq!(m.page, CATEGORY_BASE + 4);
    m.press(RIGHT);
    assert_eq!(m.page, CATEGORY_BASE + 5);
    m.press(RIGHT);
    assert_eq!(m.page, CATEGORY_BASE + 6);
    m.press(RIGHT);
    assert_eq!(m.page, CATEGORY_BASE + 7);
    assert_eq!(m.page_name(), "Melee");
    assert_eq!(m.count(), 33);
    m.press(RIGHT);
    assert_eq!(m.page, CATEGORY_BASE);
    m.press(LEFT);
    assert_eq!(m.page, CATEGORY_BASE + 7);
    m.press(LEFT);
    assert_eq!(m.page, CATEGORY_BASE + 6);
    // Rotation resets the cursor and scroll on the new category page.
    m.row = 3;
    m.top = 3;
    m.press(RIGHT);
    assert_eq!(m.page, CATEGORY_BASE + 7);
    assert_eq!((m.row, m.top), (0, 0));
    // Enter on a weapon row equips it (preview path: available and action row).
    let idx = m.index(0);
    assert!(is_weapon_row(idx));
    assert!(is_action(idx));
    assert_eq!(m.row_label(idx), "Aluminum Bat");
}

#[test]
fn section_headers_are_not_selectable() {
    let mut m = Menu::fake();
    m.page = ARMORY_PAGE;
    assert_eq!(m.count(), 10);
    let mut expected = (0..8).map(Entry::Row).collect::<Vec<_>>();
    expected.extend([
        Entry::Header("When Equipping"),
        Entry::Row(8),
        Entry::Row(9),
    ]);
    assert_eq!(full_entries(&m), expected);
    assert_eq!(subpage_target(&m, ARMORY_PAGE, 0), Some(CATEGORY_BASE));
    assert_eq!(subpage_target(&m, ARMORY_PAGE, 7), Some(CATEGORY_BASE + 7));
    assert_eq!(m.index(8), OPT_BASE + OPT_FULLY_KITTED);
    assert_eq!(m.index(9), OPT_BASE + OPT_MAX_AMMO);
    assert_eq!(m.value_at(m.index(8)), None);
    assert_eq!(m.value_at(m.index(9)), Some(0.0));
    // Cursor skips the section header between row 7 and row 8.
    m.row = 7;
    m.press(DOWN);
    assert_eq!(m.row, 8);
    m.press(DOWN);
    assert_eq!(m.row, 9);
    m.press(DOWN);
    assert_eq!(m.row, 0);
    m.press(UP);
    assert_eq!(m.row, 9);

    m.page = LOADOUT_PAGE;
    m.row = 0;
    m.top = 0;
    assert_eq!(m.count(), 6);
    assert_eq!(
        full_entries(&m),
        vec![
            Entry::Header("Weapon in Hand"),
            Entry::Row(0),
            Entry::Row(1),
            Entry::Row(2),
            Entry::Row(3),
            Entry::Header("Inventory"),
            Entry::Row(4),
            Entry::Row(5),
        ]
    );
    m.press(UP);
    assert_eq!(m.row, 5);
    m.press(DOWN);
    assert_eq!(m.row, 0);
    for _ in 0..12 {
        m.press(DOWN);
        assert!(m.row < m.count());
    }

    m.page = AMMO_PAGE;
    assert_eq!(m.count(), 4);
    assert_eq!(
        full_entries(&m),
        vec![
            Entry::Header("Magazine"),
            Entry::Row(0),
            Entry::Row(1),
            Entry::Header("Rounds"),
            Entry::Row(2),
            Entry::Row(3),
        ]
    );
    assert_eq!(m.index(0), OPT_BASE + OPT_ENDLESS_AMMO);
    assert_eq!(m.index(1), OPT_BASE + OPT_NO_RELOAD);
    assert_eq!(m.index(2), OPT_BASE + OPT_EXPLOSIVE_ROUNDS);
    assert_eq!(m.index(3), OPT_BASE + OPT_INCENDIARY_ROUNDS);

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
    assert!(m.weapons_dirty);
    m.press(RIGHT);
    assert_eq!(m.value_at(finish), Some(0.0));
    m.press(RIGHT);
    assert_eq!(m.value_at(finish), Some(1.0));
    assert_eq!(choice_label(finish, 1.0), "Graphite");
    // Drop Weapon in Hand is now an available action row (preview).
    assert_eq!(opt_available(OPT_DROP_WEAPON, false), true);
    assert!(m.value_at(OPT_BASE + OPT_DROP_WEAPON).is_some());

    m.page = DAMAGE_PAGE;
    m.row = 0;
    m.top = 0;
    assert_eq!(m.count(), 3);
    assert_eq!(m.index(0), OPT_BASE + OPT_DAMAGE_BOOST);
    assert_eq!(m.value_at(m.index(0)), Some(1.0));
    m.press(RIGHT);
    assert_eq!(m.value_at(m.index(0)), Some(1.5));
    m.press(LEFT);
    assert_eq!(m.value_at(m.index(0)), Some(1.0));
    m.page = TOOLS_PAGE;
    assert_eq!(m.count(), 1);
    assert_eq!(m.index(0), OPT_BASE + OPT_WARP_SHOT);

    m.page = WEAPONS_PAGE;
    assert_eq!(m.count(), 5);
    assert_eq!(subpage_target(&m, WEAPONS_PAGE, 0), Some(ARMORY_PAGE));
    assert_eq!(subpage_target(&m, WEAPONS_PAGE, 1), Some(LOADOUT_PAGE));
    assert_eq!(subpage_target(&m, WEAPONS_PAGE, 2), Some(AMMO_PAGE));
    assert_eq!(subpage_target(&m, WEAPONS_PAGE, 3), Some(DAMAGE_PAGE));
    assert_eq!(subpage_target(&m, WEAPONS_PAGE, 4), Some(TOOLS_PAGE));
}

#[test]
fn weapons_ini_round_trip() {
    let path = std::env::current_dir()
        .unwrap()
        .join(format!("target/test-weapons-{}.ini", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let mut m = Menu::fake();
    for (opt, value) in [
        (OPT_MAX_AMMO, 1.0),
        (OPT_ENDLESS_AMMO, 1.0),
        (OPT_NO_RELOAD, 1.0),
        (OPT_EXPLOSIVE_ROUNDS, 1.0),
        (OPT_INCENDIARY_ROUNDS, 0.0),
        (OPT_DAMAGE_BOOST, 4.5),
        (OPT_ONE_SHOT, 1.0),
        (OPT_MELEE_BOOST, 0.0),
        (OPT_WARP_SHOT, 1.0),
        (OPT_FINISH, 2.0),
    ] {
        m.weapons.set(opt, value);
    }
    // Action rows are not saved and must not dirty the section.
    m.weapons.set(OPT_REFILL_AMMO, 9.0);
    m.weapons.dirty &= !(1u32 << OPT_REFILL_AMMO);
    crate::ini::update(&path, |s| patch_ini(&m.weapons, s)).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("[Weapons]"), "{text}");
    assert!(text.contains("MaxAmmo = true"), "{text}");
    assert!(text.contains("DamageBoost = 4.5"), "{text}");
    assert!(text.contains("WarpShot = true"), "{text}");
    assert!(text.contains("IncendiaryRounds = false"), "{text}");
    assert!(text.contains("Finish = 2"), "{text}");
    assert!(!text.contains("RefillAmmo"), "{text}");
    assert!(!text.contains("KitOut"), "{text}");

    let mut loaded = Menu::fake();
    load(&mut loaded, &path);
    assert_eq!(loaded.weapons.values[OPT_MAX_AMMO], 1.0);
    assert_eq!(loaded.weapons.values[OPT_ENDLESS_AMMO], 1.0);
    assert_eq!(loaded.weapons.values[OPT_NO_RELOAD], 1.0);
    assert_eq!(loaded.weapons.values[OPT_EXPLOSIVE_ROUNDS], 1.0);
    assert_eq!(loaded.weapons.values[OPT_INCENDIARY_ROUNDS], 0.0);
    assert_eq!(loaded.weapons.values[OPT_DAMAGE_BOOST], 4.5);
    assert_eq!(loaded.weapons.values[OPT_ONE_SHOT], 1.0);
    assert_eq!(loaded.weapons.values[OPT_WARP_SHOT], 1.0);
    assert_eq!(loaded.weapons.values[OPT_FINISH], 2.0);
    assert_eq!(loaded.weapons.dirty, 0);
    assert_eq!(loaded.weapons.values[OPT_REFILL_AMMO], 0.0);

    // Out-of-range slider values are clamped on load.
    crate::ini::update(&path, |s| {
        crate::ini::patch(s, "Weapons", "DamageBoost", "99");
        crate::ini::patch(s, "Weapons", "Finish", "42");
    })
    .unwrap();
    load(&mut loaded, &path);
    assert_eq!(loaded.weapons.values[OPT_DAMAGE_BOOST], 10.0);
    assert_eq!(loaded.weapons.values[OPT_FINISH], 7.0);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn reopen_keeps_weapons_page_row_scroll_and_nav_stack() {
    let mut m = Menu::fake();
    // Home row 2 -> Weapons -> Armory -> Handguns.
    m.press(DOWN);
    m.press(DOWN);
    assert_eq!(m.row, 2);
    m.press(ENTER);
    assert_eq!(m.page, WEAPONS_PAGE);
    m.press(ENTER);
    assert_eq!(m.page, ARMORY_PAGE);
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
    assert!(m.nav.len() == 1);
    m.prepare_open();
    m.press(BACK);
    assert_eq!(m.page, WEAPONS_PAGE);
    m.press(BACK);
    assert_eq!(m.page, HOME_PAGE);
    assert_eq!(m.row, 2);
    // Out-of-range remembered weapons row/top clamp on reopen.
    m.page = LOADOUT_PAGE;
    m.row = 999;
    m.top = 999;
    m.prepare_open();
    assert_eq!(m.row, 5);
    assert!(m.top <= m.row && m.top + 7 >= m.row);
}

#[test]
fn favorites_work_for_new_pages_and_rows() {
    let mut m = Menu::fake();
    // Home row 2 is Weapons (Favorites, Player, Weapons, Settings).
    for _ in 0..2 {
        m.press(DOWN);
    }
    assert_eq!(m.row, 2);
    assert_eq!(m.fav_target_at(2), Some(Fav::Page(WEAPONS_PAGE)));
    m.press(FAV);
    assert!(m.is_favorited(Fav::Page(WEAPONS_PAGE)));
    m.press(ENTER);
    assert_eq!(m.page, WEAPONS_PAGE);
    m.press(FAV);
    assert!(m.is_favorited(Fav::Page(ARMORY_PAGE)));
    m.press(ENTER);
    assert_eq!(m.page, ARMORY_PAGE);
    assert_eq!(m.fav_target_at(0), Some(Fav::Page(CATEGORY_BASE)));
    assert_eq!(m.fav_target_at(8), Some(Fav::Row(OPT_BASE + OPT_FULLY_KITTED)));
    assert_eq!(m.fav_target_at(9), Some(Fav::Row(OPT_BASE + OPT_MAX_AMMO)));
    m.press(FAV); // Handguns category page
    for _ in 0..8 {
        m.press(DOWN);
    }
    m.press(FAV); // Fully Kitted
    m.press(DOWN);
    m.press(FAV); // Max Ammo
    assert_eq!(
        m.favorites,
        vec![
            Fav::Page(WEAPONS_PAGE),
            Fav::Page(ARMORY_PAGE),
            Fav::Page(CATEGORY_BASE),
            Fav::Row(OPT_BASE + OPT_FULLY_KITTED),
            Fav::Row(OPT_BASE + OPT_MAX_AMMO),
        ]
    );
    // Back returns to the parent page through the navigation stack.
    m.press(BACK);
    assert_eq!(m.page, WEAPONS_PAGE);
    m.press(BACK);
    assert_eq!(m.page, 0);
    assert_eq!(m.row, 2);

    // Encode/decode round-trips every new kind of token.
    let mut all = m.favorites.clone();
    all.push(Fav::Page(CATEGORY_BASE + 2));
    all.push(Fav::Page(TOOLS_PAGE));
    let encoded = crate::menu::encode_favorites(&all);
    assert!(encoded.contains("page:Armory.Rifles"));
    assert!(encoded.contains("row:Weapons.MaxAmmo"));
    assert_eq!(crate::menu::decode_favorites(&encoded), all);

    // Favorites page toggles available new rows and ignores unavailable ones.
    let mut f = Menu::fake();
    f.favorites = vec![
        Fav::Page(ARMORY_PAGE),
        Fav::Row(OPT_BASE + OPT_MAX_AMMO),
        Fav::Row(OPT_BASE + OPT_FULLY_KITTED),
    ];
    f.page = FAV_PAGE;
    f.row = 1;
    f.press(ENTER);
    assert_eq!(f.value_at(OPT_BASE + OPT_MAX_AMMO), Some(1.0));
    f.press(ENTER);
    assert_eq!(f.value_at(OPT_BASE + OPT_MAX_AMMO), Some(0.0));
    f.row = 2;
    f.press(ENTER);
    assert_eq!(f.value_at(OPT_BASE + OPT_FULLY_KITTED), None);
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
    m.weapons.values[OPT_WARP_SHOT] = 1.0;
    assert_eq!(m.status(2), Some(true));
    m.weapons.values[OPT_WARP_SHOT] = 0.0;
    assert_eq!(m.status(2), Some(false));
}
