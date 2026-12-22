use super::{ini::*, keys::*, menu::*};
use crate::tabs::favorites::FAV_PAGE;
use crate::tabs::player::{
    CLEAN_UP, FAST_SWIM,
    FREECAM_PAGE, NOCLIP, NOCLIP_BASE_SPEED, NOCLIP_INVERT_Y, NOCLIP_PAGE, FREEZE_SELF,
    BODY_PAGE, CLOTHING_PAGE, OUTFITS_PAGE, FOOT_PAGE, HEALTH_PAGE, KEEP_VITALS, LAUNCH_UP, LONG_GUNS_ROW, LOOK_PAGE, MOVEMENT_PAGE,
    NEVER_RAGDOLL, NO_COLLISION, NO_GLASSES_ROW, NO_GRAVITY, NO_HAT_ROW, OPACITY, OUTFIT_JASON,
    OUTFIT_LUCIA, OUTFIT_OTHER, OUTFIT_RANDOM, PHYSIQUE, PLAYER_INVINCIBLE, PLAYER_NO_POLICE,
    PLAYER_PAGE, PLAYER_RESTORE_VITALS, PLAYER_WANTED_LEVEL, PROT_BULLETS,
    PROT_EXPLOSIONS, PROT_FALLS, PROT_FIRE, PROT_MELEE, ROWS, ROW_COUNT, RUN_SPEED, SIZE,
    SPECIAL_ABILITY, STANCE, SUBPAGES, SUPER_JUMP, UNDRESS_ROW, UNLIMITED_BREATH, UNLIMITED_STAMINA,
    WANTED_PAGE, step,
};
use crate::tabs::settings::SETTINGS_PAGE;
fn page_row(page: usize, global: usize) -> usize {
    let mut m = Menu::fake();
    m.page = page;
    (0..m.count())
        .find(|&r| m.index(r) == global)
        .unwrap()
}
#[test]
fn transitions() {
    let mut m = Menu::fake();
    // Search and Favorites precede feature tabs; Settings is the last Home row.
    assert_eq!(m.count(), m.home_index("Settings") + 1);
    for label in ["Settings", "HUD", "Animations", "Extras", "Missions", "World", "Teleport", "Vehicles", "Weapons", "Player"] {
        m.press(UP);
        assert_eq!(m.row, m.home_index(label));
    }
    m.press(ENTER);
    assert_eq!(m.page, PLAYER_PAGE);
    assert_eq!(m.count(), SUBPAGES.len());
    m.press(ENTER);
    assert_eq!(m.page, HEALTH_PAGE);
    assert_eq!(m.row, 0);
    // Cursor skips the "Protection" header on the way down and up.
    m.press(DOWN);
    assert_eq!(m.row, 1);
    assert_eq!(m.index(m.row), PROT_BULLETS);
    m.press(UP);
    assert_eq!(m.row, 0);
    // Back to Player keeps the Health row, then back to Home keeps Player.
    m.press(BACK);
    assert_eq!(m.page, PLAYER_PAGE);
    assert_eq!(m.row, 0);
    m.press(BACK);
    assert_eq!(m.page, HOME_PAGE);
    assert_eq!(m.row, m.home_index("Player"));
    // Settings page, then back.
    m.press(DOWN);
    m.press(DOWN);
    assert_eq!(m.home_name(m.row), "Vehicles");
    m.press(DOWN);
    assert_eq!(m.row, m.home_index("Teleport"));
    m.press(DOWN);
    assert_eq!(m.row, m.home_index("World"));
    m.press(DOWN);
    assert_eq!(m.row, m.home_index("Missions"));
    m.press(DOWN);
    assert_eq!(m.row, m.home_index("Extras"));
    m.press(DOWN);
    assert_eq!(m.row, m.home_index("Animations"));
    m.press(DOWN);
    assert_eq!(m.row, m.home_index("HUD"));
    m.press(DOWN);
    assert_eq!(m.row, m.home_index("Settings"));
    m.press(ENTER);
    assert_eq!(m.page, SETTINGS_PAGE);
    m.press(BACK);
    assert_eq!(m.page, HOME_PAGE);
    assert_eq!(m.row, m.home_index("Settings"));
    // Back on Home closes the menu.
    for _ in 0..m.home_index("Settings") {
        m.press(UP);
    }
    assert_eq!(m.row, 0);
    assert!(m.press(BACK));
}
#[test]
fn values() {
    for i in 1..10 {
        if i == 5 {
            continue;
        }
        let mut v = step(i, 0., false);
        loop {
            let n = step(i, v, true);
            if n == v {
                break;
            }
            assert_eq!(step(i, n, false), v);
            v = n;
        }
    }
    assert_eq!(step(6, 0., true), 10.);
    assert_eq!(number(0.1 + 0.2), "0.3");
    // Player number rows: Run Speed 1.0..1.15, Opacity four levels.
    assert_eq!(step(RUN_SPEED, 1.0, true), 1.05);
    assert_eq!(step(RUN_SPEED, 1.05, false), 1.0);
    assert_eq!(step(RUN_SPEED, 1.15, true), 1.15);
    assert_eq!(step(OPACITY, 0., true), 33.);
    assert_eq!(step(OPACITY, 33., true), 67.);
    assert_eq!(step(OPACITY, 67., true), 100.);
    assert_eq!(step(OPACITY, 100., true), 100.);
    assert_eq!(step(OPACITY, 100., false), 67.);
    assert_eq!(step(OPACITY, 33., false), 0.);
    assert_eq!(step(OPACITY, 0., false), 0.);
    // Old/stale values snap onto the nearest real level before stepping.
    assert_eq!(step(OPACITY, 25., true), 33.);
    assert_eq!(step(OPACITY, 50., false), 33.);
    assert_eq!(step(OPACITY, 50., true), 67.);
    assert_eq!(step(OPACITY, 75., false), 67.);
}

#[test]
fn opacity_level_table_and_old_value_mapping() {
    use crate::player::{
        normalize_opacity_pct, opacity_level_index, OPACITY_LEVEL_ALPHA, OPACITY_LEVEL_COUNT,
        OPACITY_LEVEL_PCT,
    };
    // Four real levels: 2-bit alpha buckets (alpha >> 6) labelled 0/33/67/100 %.
    assert_eq!(OPACITY_LEVEL_COUNT, 4);
    assert_eq!(OPACITY_LEVEL_PCT, [0, 33, 67, 100]);
    assert_eq!(OPACITY_LEVEL_ALPHA, [0, 85, 170, 255]);
    for (i, (&pct, &alpha)) in OPACITY_LEVEL_PCT
        .iter()
        .zip(OPACITY_LEVEL_ALPHA.iter())
        .enumerate()
    {
        assert_eq!(opacity_level_index(pct), i);
        assert_eq!(normalize_opacity_pct(pct), pct);
        // Each representative alpha hits bucket i (reset/255 hits opaque bucket 3).
        assert_eq!(alpha >> 6, i as u32);
    }
    // Old saved percentages in 5/10 % steps map to the nearest real level (ties lower).
    for (old, want) in [
        (0, 0),
        (5, 0),
        (10, 0),
        (16, 0),
        (17, 33),
        (20, 33),
        (25, 33),
        (30, 33),
        (40, 33),
        (49, 33),
        (50, 33),
        (51, 67),
        (60, 67),
        (67, 67),
        (70, 67),
        (75, 67),
        (80, 67),
        (83, 67),
        (84, 100),
        (90, 100),
        (95, 100),
        (100, 100),
    ] {
        assert_eq!(normalize_opacity_pct(old), want, "old {old}%");
    }
    assert_eq!(normalize_opacity_pct(150), 100);
}
#[test]
fn preservation() {
    let mut s = "\u{feff}[A]\r\n K = 1  ; test\r\n[B]\r\nK=3".to_string();
    patch(&mut s, "A", "K", "true");
    patch(&mut s, "A", "New", "2");
    patch(&mut s, "C", "K", "4");
    assert_eq!(
        s,
        "\u{feff}[A]\r\n K = true  ; test\r\nNew = 2\r\n[B]\r\nK=3\r\n[C]\r\nK = 4\r\n"
    );
}
#[test]
fn held() {
    let mut f = KeyFilter::default();
    for k in [ENTER, BACK, UP, 113] {
        assert!(!f.event(k, true, false));
        assert!(!f.event(k, true, true));
        assert!(!f.event(k, false, true));
        assert!(f.event(k, true, true));
        assert!(f.pending());
        assert!(f.event(k, true, false));
        assert!(f.event(k, false, false));
        assert!(!f.pending());
    }
}
#[test]
fn repeat() {
    let mut r = Repeat::default();
    r.start(LEFT, 1);
    assert_eq!(r.tick(400), None);
    assert_eq!(r.tick(401), Some(LEFT));
    assert_eq!(r.tick(441), Some(LEFT));
    r.stop(LEFT);
    assert_eq!(r.tick(500), None);
}
#[test]
fn combinations() {
    for k in NAV.into_iter().chain([113]) {
        assert!(eligible(k, 113, true, true, false));
        assert!(!eligible(k, 113, true, true, true));
        assert!(!eligible(k, 113, true, false, false));
        assert!(!eligible(k, 113, false, true, false));
    }
    for k in [9, 65, 87, 114, 115, 122, 91, 17, 18] {
        assert!(!eligible(k, 113, true, true, false))
    }
}
#[test]
fn saves() {
    let mut t = SaveTimer::default();
    assert!(!t.due(true, 10));
    assert!(!t.due(true, 309));
    assert!(!t.due(false, 608));
    assert!(t.due(false, 609));
    assert!(!t.due(false, 900));
    let mut m = Menu::fake();
    // Freecam rows live on their own Player > Movement > Freecam page and keep their indices.
    m.page = FREECAM_PAGE;
    m.row = page_row(FREECAM_PAGE, 1);
    m.top = m.row.saturating_sub(7);
    m.press(RIGHT);
    assert_eq!(m.tabs.player.values[1], Some(5.5));
    assert_eq!(m.tabs.player.dirty[1], Some(5.5));
    assert_eq!(m.tabs.player.dirty.iter().flatten().count(), 1);
    assert_eq!(crate::tabs::player::encode(10, 1.), ("Freecam", "true".into()));
    assert_eq!(crate::tabs::player::encode(13, 0.), ("Freecam", "false".into()));
    assert_eq!(crate::tabs::player::encode(14, 1.), ("LongGunCarry", "1".into()));
    assert_eq!(crate::tabs::player::encode(16, 1.), ("ClothingHider", "1".into()));
}
#[test]
fn external_hotkeys() {
    let mut m = Menu::fake();
    assert_eq!(m.tabs.player.dirty, [None; ROW_COUNT]);
    for (n, (s, e)) in [(0, 0, 14), (1, 14, 15), (2, 15, 18)].into_iter().enumerate().map(
        |(n, (_, s, e))| (n, (s, e)),
    ) {
        m.read_module(n, |_| Some(1.));
        for i in s..e {
            assert_eq!(m.tabs.player.values[i], Some(1.), "module {n} row {i}");
        }
        m.read_module(n, |_| Some(0.));
        for i in s..e {
            assert_eq!(m.tabs.player.values[i], Some(0.), "module {n} row {i}");
        }
        m.read_module(n, |_| None);
        for i in s..e {
            assert_eq!(m.tabs.player.values[i], None, "module {n} row {i}");
        }
    }
    assert_eq!(m.tabs.player.dirty, [None; ROW_COUNT]);
}
#[test]
fn atomic_file() {
    let path = std::env::current_dir()
        .unwrap()
        .join(format!("target/test-{}.ini", std::process::id()));
    assert_eq!(toggle(&path).unwrap(), 113);
    update(&path, |s| patch(s, "ModMenu", "ToggleKey", "F7")).unwrap();
    assert_eq!(toggle(&path).unwrap(), 118);
    std::fs::remove_file(path).unwrap();
}
#[test]
fn sound_cues() {
    use crate::sound::{Cue, decide_cue};
    let toggle = 113;
    let mut m = Menu::fake();

    m.row = m.home_index("Favorites");
    let before = m.clone();
    let closed = m.press(DOWN);
    assert_eq!(decide_cue(DOWN, toggle, &before, &m, closed), Some(Cue::Navigate));

    // Enter Player.
    let before = m.clone();
    let closed = m.press(ENTER);
    assert_eq!(decide_cue(ENTER, toggle, &before, &m, closed), Some(Cue::Select));

    // Enter Health sub page.
    let before = m.clone();
    let closed = m.press(ENTER);
    assert_eq!(decide_cue(ENTER, toggle, &before, &m, closed), Some(Cue::Select));

    // Toggle switch with Enter -> Toggle.
    let before = m.clone();
    let closed = m.press(ENTER);
    assert_eq!(decide_cue(ENTER, toggle, &before, &m, closed), Some(Cue::Toggle));

    // Left on an already-Off row changes nothing -> no sound (move to Bullets).
    m.press(DOWN);
    assert_eq!(m.index(m.row), PROT_BULLETS);
    let before = m.clone();
    let closed = m.press(LEFT);
    assert_eq!(decide_cue(LEFT, toggle, &before, &m, closed), None);

    // Back to Player -> Back.
    let before = m.clone();
    let closed = m.press(BACK);
    assert_eq!(decide_cue(BACK, toggle, &before, &m, closed), Some(Cue::Back));

    // Enter Movement and On Foot -> Right steps the Run Speed slider.
    m.press(DOWN);
    m.press(ENTER);
    assert_eq!(m.page, MOVEMENT_PAGE);
    m.press(ENTER);
    assert_eq!(m.page, FOOT_PAGE);
    assert_eq!(m.index(m.row), RUN_SPEED);
    let before = m.clone();
    let closed = m.press(RIGHT);
    assert_eq!(decide_cue(RIGHT, toggle, &before, &m, closed), Some(Cue::Slider));

    // Back through Movement and Player to Home.
    m.press(BACK);
    m.press(BACK);
    m.press(BACK);
    assert_eq!(m.page, HOME_PAGE);
    let before = m.clone();
    let closed = m.press(BACK);
    assert!(closed);
    assert_eq!(decide_cue(BACK, toggle, &before, &m, closed), Some(Cue::Close));
    assert_eq!(crate::sound::cue_sound(Cue::Close), crate::sound::CUE_CLOSE);

    // Toggle key closes menu -> Close.
    assert_eq!(decide_cue(toggle, toggle, &m, &m, true), Some(Cue::Close));
}
#[test]
fn player_tab() {
    use crate::sound::{Cue, decide_cue};
    let toggle = 113;
    let mut m = Menu::fake();
    assert_eq!(m.page_name(), "Mods");

    // Open Player.
    m.row = m.home_index("Player");
    m.press(ENTER);
    assert_eq!(m.page, PLAYER_PAGE);
    assert_eq!(m.page_name(), "Player");
    assert_eq!(m.count(), SUBPAGES.len());
    let names: Vec<&str> = (0..SUBPAGES.len())
        .map(|r| {
            m.row = r;
            let _ = m.focused_fav_target();
            SUBPAGES[r].0
        })
        .collect();
    assert_eq!(
        names,
        vec![
            "Health",
            "Movement",
            "Look",
            "Wanted",
            "Cash",
            "First Person",
            "Protagonist",
            "Criminal Profile",
            "Relationship",
        ]
    );

    // Health: Invincible is row 0; Enter toggles it.
    m.row = 0;
    m.press(ENTER);
    assert_eq!(m.page, HEALTH_PAGE);
    m.press(ENTER);
    assert_eq!(m.tabs.player.values[PLAYER_INVINCIBLE], Some(1.));
    m.press(ENTER);
    assert_eq!(m.tabs.player.values[PLAYER_INVINCIBLE], Some(0.));

    // Cursor skips the "Protection" header; Bullets is the first protection.
    m.press(DOWN);
    assert_eq!(m.index(m.row), PROT_BULLETS);
    let before = m.clone();
    let closed = m.press(ENTER);
    assert_eq!(m.tabs.player.values[PROT_BULLETS], Some(1.));
    assert_eq!(decide_cue(ENTER, toggle, &before, &m, closed), Some(Cue::Toggle));

    // Restore Vitals is an action row; Enter plays Confirm, Left/Right stay silent.
    m.row = page_row(HEALTH_PAGE, PLAYER_RESTORE_VITALS);
    let before = m.clone();
    let closed = m.press(LEFT);
    assert_eq!(decide_cue(LEFT, toggle, &before, &m, closed), None);
    let before = m.clone();
    let closed = m.press(ENTER);
    assert_eq!(decide_cue(ENTER, toggle, &before, &m, closed), Some(Cue::Confirm));

    // Wanted sub page: Wanted Level 0..=6, Never Wanted clears it and vice versa.
    m.press(BACK);
    m.row = 3;
    m.press(ENTER);
    assert_eq!(m.page, WANTED_PAGE);
    for want in 1..=6 {
        m.press(RIGHT);
        assert_eq!(m.tabs.player.values[PLAYER_WANTED_LEVEL], Some(want as f64));
    }
    m.press(RIGHT);
    assert_eq!(m.tabs.player.values[PLAYER_WANTED_LEVEL], Some(6.));
    m.press(DOWN);
    m.press(ENTER);
    assert_eq!(m.tabs.player.values[PLAYER_NO_POLICE], Some(1.));
    assert_eq!(m.tabs.player.values[PLAYER_WANTED_LEVEL], Some(0.));
    m.press(UP);
    m.press(RIGHT);
    assert_eq!(m.tabs.player.values[PLAYER_WANTED_LEVEL], Some(1.));
    assert_eq!(m.tabs.player.values[PLAYER_NO_POLICE], Some(0.));

    // Look holds the old Clothing rows.
    m.press(BACK);
    assert_eq!(m.page, PLAYER_PAGE);
    assert_eq!(m.row, 3);
    m.press(UP);
    m.press(ENTER);
    assert_eq!(m.page, LOOK_PAGE);
    m.row = 1;
    m.press(ENTER);
    assert_eq!(m.page, CLOTHING_PAGE);
    for id in [UNDRESS_ROW, NO_HAT_ROW, NO_GLASSES_ROW] {
        assert_eq!(m.index(page_row(CLOTHING_PAGE, id)), id);
    }
    m.press(BACK);

    // Movement has two link rows opening the NoClip and Freecam sub-pages.
    m.press(BACK);
    assert_eq!(m.page, PLAYER_PAGE);
    m.row = 1;
    m.press(ENTER);
    assert_eq!(m.page, MOVEMENT_PAGE);
    assert_eq!(m.count(), 5);
    m.page = MOVEMENT_PAGE;
    assert_eq!(m.row_view(3).label, "NoClip");
    m.row = 3;
    m.press(ENTER);
    assert_eq!(m.page, NOCLIP_PAGE);
    assert_eq!(m.breadcrumb(), "MODS / PLAYER / MOVEMENT / NOCLIP");
    assert_eq!(m.row, 0);
    assert_eq!(m.index(0), NOCLIP);
    m.press(BACK);
    assert_eq!(m.page, MOVEMENT_PAGE);
    assert_eq!(m.row, 3);
    m.row = 4;
    assert_eq!(m.row_view(4).label, "Freecam");
    m.press(ENTER);
    assert_eq!(m.page, FREECAM_PAGE);
    assert_eq!(m.breadcrumb(), "MODS / PLAYER / MOVEMENT / FREECAM");
    assert_eq!(m.row, 0);
    assert_eq!(m.index(0), 0);
    assert_eq!(m.index(1), 1);
    m.press(BACK);
    assert_eq!(m.page, MOVEMENT_PAGE);
    assert_eq!(m.row, 4);
}
#[test]
fn reopen_keeps_page_row_scroll_and_back_path() {
    let mut m = Menu::fake();
    m.row = m.home_index("Player");
    m.press(ENTER); // Player
    m.press(DOWN);
    m.press(ENTER); // Movement
    assert_eq!(m.page, MOVEMENT_PAGE);
    m.row = 3; // NoClip link row
    m.top = 0;
    m.nav = vec![(FAV_PAGE, 2)];
    m.capturing_key = true;
    m.prepare_open();
    assert_eq!(m.page, MOVEMENT_PAGE);
    assert_eq!(m.row, 3);
    assert_eq!(m.top, 0);
    assert_eq!(m.nav, vec![(FAV_PAGE, 2)]);
    assert!(!m.capturing_key);
    // Nested NoClip page keeps its row/top too.
    m.page = NOCLIP_PAGE;
    m.row = 1;
    m.top = 1;
    m.prepare_open();
    assert_eq!(m.index(m.row), NOCLIP_BASE_SPEED);
    // An out-of-range row clamps to the last selectable row, and top follows.
    m.row = 999;
    m.top = 999;
    m.prepare_open();
    assert_eq!(m.row, m.count() - 1);
    assert!(m.top <= m.row && m.top + 7 >= m.row);
    assert_eq!(m.index(m.row), NOCLIP_INVERT_Y);
    // A valid row on another sub page is kept as-is, including top.
    m.page = HEALTH_PAGE;
    m.row = 9;
    m.top = 4;
    m.nav.clear();
    m.prepare_open();
    assert_eq!(m.page, HEALTH_PAGE);
    assert_eq!(m.row, 9);
    assert_eq!(m.top, 4);
}
#[test]
fn renamed_labels_keep_ini_keys_and_favorite_tokens() {
    assert_eq!(ROWS[LONG_GUNS_ROW].0, "Enabled");
    assert_eq!(ROWS[LONG_GUNS_ROW].1, "NPCs Ignore Slung Guns");
    assert_eq!(Fav::decode("row:LongGuns.Enabled"), Some(Fav::Row(LONG_GUNS_ROW)));
    assert_eq!(Fav::Row(LONG_GUNS_ROW).encode().as_deref(), Some("row:LongGuns.Enabled"));
    assert_eq!(ROWS[SPECIAL_ABILITY].0, "SpecialAbility");
    assert_eq!(ROWS[SPECIAL_ABILITY].1, "Unlimited Special Ability");
    assert_eq!(Fav::decode("row:Player.SpecialAbility"), Some(Fav::Row(SPECIAL_ABILITY)));
    assert_eq!(
        Fav::Row(SPECIAL_ABILITY).encode().as_deref(),
        Some("row:Player.SpecialAbility")
    );
}
#[test]
fn player_hubs_preserve_navigation_and_page_tokens() {
    let mut m = Menu::fake();
    for (hub, labels) in [
        (MOVEMENT_PAGE, &["On Foot", "Water", "Physics", "NoClip", "Freecam"][..]),
        (LOOK_PAGE, &["Body Shape", "Undress", "Outfits", "Model Changer"][..]),
    ] {
        m.page = hub;
        assert_eq!(m.count(), labels.len());
        for (row, label) in labels.iter().enumerate() {
            m.row = row;
            assert_eq!(m.row_view(row).label, *label);
            let Some(Fav::Page(target)) = m.focused_fav_target() else { panic!("missing link") };
            let token = Fav::Page(target).encode().unwrap();
            assert_eq!(Fav::decode(&token), Some(Fav::Page(target)));
            let breadcrumb = format!("{} / {}", m.breadcrumb(), label.to_uppercase());
            m.press(ENTER);
            assert_eq!(m.page, target);
            assert_eq!(m.breadcrumb(), breadcrumb);
            assert_eq!(m.parent_of(target), (hub, row));
            m.press(BACK);
            assert_eq!((m.page, m.row), (hub, row));
        }
    }
    m.page = FOOT_PAGE;
    m.row = 0;
    assert_eq!(m.index(m.row), RUN_SPEED);
    m.press(UP);
    assert_eq!(m.index(m.row), STANCE);
    m.press(DOWN);
    assert_eq!(m.index(m.row), RUN_SPEED);
    m.page = crate::tabs::player::SOFT_BODY_PAGE;
    assert_eq!(m.index(m.count() - 1), CLEAN_UP);
    m.page = BODY_PAGE;
    assert_eq!(m.count(), 3);
    assert_eq!(m.index(0), usize::MAX);
    m.page = CLOTHING_PAGE;
    assert_eq!(m.index(m.count() - 1), crate::tabs::player::INCLUDE_NPCS_ROW);
    assert_eq!(Fav::Page(CLOTHING_PAGE).encode().as_deref(), Some("page:LookClothing"));
    let migrated = Fav::decode("page:LookMoreClothing").unwrap();
    assert_eq!(migrated, Fav::Page(OUTFITS_PAGE));
    assert_eq!(migrated.encode().as_deref(), Some("page:LookOutfits"));
    m.page = OUTFITS_PAGE;
    assert_eq!(m.index(0), crate::tabs::player::RESTORE_STORY_OUTFIT);
    // Wanted has no headers.
    m.page = WANTED_PAGE;
    assert!(!full_entries(&m).iter().any(|e| matches!(e, Entry::Header(_))));
    m.row = 0;
    m.press(DOWN);
    assert_eq!(m.index(m.row), PLAYER_NO_POLICE);
}
#[test]
fn slung_guns_favorites_follow_the_row_to_wanted() {
    let mut m = Menu::fake();
    m.page = LOOK_PAGE;
    assert!((0..m.count()).all(|row| m.index(row) != LONG_GUNS_ROW));
    m.page = WANTED_PAGE;
    let id = m.index(page_row(WANTED_PAGE, LONG_GUNS_ROW));
    assert_eq!(id, LONG_GUNS_ROW);
    for token in ["page:LongGuns", "row:LongGuns.Enabled"] {
        assert_eq!(Fav::decode(token), Some(Fav::Row(id)));
    }
}

#[test]
fn favorites_system() {
    use crate::sound::{Cue, decide_cue};
    let toggle = 113;
    let mut m = Menu::fake();

    // Neither projection may be favorited.
    m.press(FAV);
    assert!(m.favorites.is_empty());
    m.press(DOWN);
    let before = m.clone();
    m.press(FAV);
    assert!(m.favorites.is_empty());
    assert_eq!(decide_cue(FAV, toggle, &before, &m, false), None);

    // Favorite Player on Home.
    m.press(DOWN);
    let before = m.clone();
    m.press(FAV);
    assert_eq!(m.favorites, vec![Fav::Page(PLAYER_PAGE)]);
    assert_eq!(decide_cue(FAV, toggle, &before, &m, false), Some(Cue::Change));

    // Enter Player and favorite the Movement sub page (row 1), then enter it.
    m.press(ENTER);
    m.press(DOWN);
    m.press(FAV);
    assert_eq!(m.favorites[1], Fav::Page(MOVEMENT_PAGE));
    m.press(ENTER);
    assert_eq!(m.page, MOVEMENT_PAGE);

    m.press(ENTER);
    assert_eq!(m.page, FOOT_PAGE);
    m.press(FAV); // Run Speed (first selectable row)
    m.press(DOWN); // Super Jump
    m.press(FAV);
    assert_eq!(
        m.favorites,
        vec![
            Fav::Page(PLAYER_PAGE),
            Fav::Page(MOVEMENT_PAGE),
            Fav::Row(RUN_SPEED),
            Fav::Row(SUPER_JUMP),
        ]
    );

    // New rows encode/decode.
    assert_eq!(Fav::Row(PROT_BULLETS).encode().as_deref(), Some("row:Player.Bullets"));
    assert_eq!(Fav::Row(NOCLIP).encode().as_deref(), Some("row:Player.NoClip"));
    assert_eq!(Fav::decode("row:Player.FlyMode"), None);
    assert_eq!(Fav::Row(SPECIAL_ABILITY).encode().as_deref(), Some("row:Player.SpecialAbility"));
    assert_eq!(Fav::decode("row:Player.Bullets"), Some(Fav::Row(PROT_BULLETS)));
    assert_eq!(Fav::decode("page:Movement"), Some(Fav::Page(MOVEMENT_PAGE)));
    let encoded = encode_favorites(&m.favorites);
    assert_eq!(
        decode_favorites(&format!("{encoded},row:Bogus.Key,page:Nope")),
        m.favorites
    );

    // Old page/row tokens for Freecam, NoClip, Long Guns and Clothing resolve.
    assert_eq!(Fav::decode("page:Freecam"), Some(Fav::Page(FREECAM_PAGE)));
    assert_eq!(Fav::decode("page:NoClip"), Some(Fav::Page(NOCLIP_PAGE)));
    assert_eq!(Fav::decode("page:Clothing"), Some(Fav::Page(LOOK_PAGE)));
    assert_eq!(Fav::decode("page:LongGuns"), Some(Fav::Row(LONG_GUNS_ROW)));
    for (key, row) in [
        ("Active", 0),
        ("BaseSpeed", 1),
        ("SprintSpeed", 2),
        ("FastMultiplier", 3),
        ("SlowMultiplier", 4),
        ("SprintToggle", 5),
        ("Fov", 6),
        ("MouseSensitivity", 7),
        ("PadSensitivity", 8),
        ("PadDeadzone", 9),
        ("InvertY", 10),
    ] {
        assert_eq!(Fav::decode(&format!("row:Freecam.{key}")), Some(Fav::Row(row)), "{key}");
    }
    assert_eq!(Fav::decode("row:Player.NoClip"), Some(Fav::Row(NOCLIP)));
    assert_eq!(
        Fav::decode("row:NoClip.BaseSpeed"),
        Some(Fav::Row(NOCLIP_BASE_SPEED))
    );
    assert_eq!(
        Fav::Row(NOCLIP_BASE_SPEED).encode().as_deref(),
        Some("row:NoClip.BaseSpeed")
    );
    assert_eq!(Fav::decode("row:LongGuns.Enabled"), Some(Fav::Row(LONG_GUNS_ROW)));
    assert_eq!(Fav::decode("row:Clothing.Enabled"), Some(Fav::Row(UNDRESS_ROW)));
    assert_eq!(Fav::decode("row:Clothing.HideHat"), Some(Fav::Row(NO_HAT_ROW)));
    assert_eq!(Fav::decode("row:Clothing.HideGlasses"), Some(Fav::Row(NO_GLASSES_ROW)));
    // Label rename keeps the legacy key/path token for favourites and keybinds.
    assert_eq!(
        Fav::decode("row:Clothing.IncludeNpcs"),
        Some(Fav::Row(crate::tabs::player::INCLUDE_NPCS_ROW))
    );
    assert_eq!(
        Fav::Row(crate::tabs::player::INCLUDE_NPCS_ROW)
            .encode()
            .as_deref(),
        Some("row:Clothing.IncludeNpcs")
    );
    assert_eq!(Fav::decode("row:Player.Invincible"), Some(Fav::Row(PLAYER_INVINCIBLE)));
    assert_eq!(Fav::decode("row:Player.NoPolice"), Some(Fav::Row(PLAYER_NO_POLICE)));
    // The open-menu rows left Settings; their old tokens are dropped, not decoded.
    assert_eq!(Fav::decode("row:Settings.ToggleKey"), None);
    assert_eq!(Fav::decode("row:Settings.ControllerOpen"), None);
    let migrated = decode_favorites(
        "page:Freecam,page:Clothing,page:LongGuns,row:Freecam.Fov,row:LongGuns.Enabled,row:Clothing.HideHat",
    );
    assert_eq!(
        migrated,
        vec![
            Fav::Page(FREECAM_PAGE),
            Fav::Page(LOOK_PAGE),
            Fav::Row(LONG_GUNS_ROW),
            Fav::Row(6),
            Fav::Row(NO_HAT_ROW),
        ]
    );

    // Return through Movement and Player to Home, then open Favorites.
    m.press(BACK);
    m.press(BACK);
    m.press(BACK);
    m.press(UP);
    assert_eq!(m.page, HOME_PAGE);
    assert_eq!(m.row, m.home_index("Favorites"));
    m.press(ENTER);
    assert_eq!(m.page, FAV_PAGE);
    assert_eq!(m.count(), 4);
    // Opening a favorited page from Favorites returns to Favorites on Back.
    m.press(ENTER); // Player
    assert_eq!(m.page, PLAYER_PAGE);
    m.press(BACK);
    assert_eq!(m.page, FAV_PAGE);
    assert_eq!(m.row, 0);
    // Move to Movement page entry and open it.
    m.press(DOWN);
    m.press(ENTER);
    assert_eq!(m.page, MOVEMENT_PAGE);
    m.press(BACK);
    assert_eq!(m.page, FAV_PAGE);
    assert_eq!(m.row, 1);

    // Live toggle/slider/action work directly inside Favorites.
    m.row = 2; // Run Speed
    m.press(RIGHT);
    assert_eq!(m.tabs.player.values[RUN_SPEED], Some(1.05));
    // Pressing F inside Favorites removes the focused item and clamps the cursor.
    let before = m.clone();
    m.press(FAV);
    assert_eq!(decide_cue(FAV, toggle, &before, &m, false), Some(Cue::Change));
    assert_eq!(m.favorites.len(), 3);
    assert_eq!(m.row, 2);
}
#[test]
fn settings_and_keybinds() {
    use crate::pad::PadCombo;
    let mut m = Menu::fake();

    // Open Settings (first row of the MENU area).
    m.row = m.home_index("Settings");
    m.press(ENTER);
    assert_eq!(m.page, SETTINGS_PAGE);
    assert_eq!(m.count(), 7);
    assert_eq!(m.row_view(0).label, "Menu Scale");
    assert_eq!(m.row_view(1).label, "Language");
    assert_eq!(m.row_view(2).label, "Button Icons");
    assert_eq!(m.row_view(3).label, "Remember Options");
    assert_eq!(m.row_view(4).label, "Presets");
    assert_eq!(m.row_view(5).label, "Keyboard Shortcuts");
    assert_eq!(m.row_view(6).label, "Reset to Defaults");
    assert!(matches!(m.row_view(3).widget, crate::core::tab::Widget::Switch { on: true }));

    // The two open-menu rows live on Keyboard Shortcuts (rows 0 and 1) and stay editable.
    m.page = crate::tabs::settings::BINDS_PAGE;
    m.row = 0;
    assert_eq!(m.row_view(0).label, "Open Menu (Keyboard)");

    // Cycle Open Menu (Keyboard) with Right/Left.
    assert_eq!(m.toggle_key, 113); // F2
    m.press(RIGHT);
    assert_eq!(m.toggle_key, 114); // F3
    assert!(m.tabs.settings.dirty);
    m.press(LEFT);
    assert_eq!(m.toggle_key, 113); // F2

    // Enter starts capture mode; Esc cancels; valid key (Insert = 45) binds it.
    m.press(ENTER);
    assert!(m.capturing_key);
    assert!(!m.apply_captured_key(ESC));
    assert!(!m.capturing_key);
    assert_eq!(m.toggle_key, 113);

    m.press(ENTER);
    assert!(m.apply_captured_key(45));
    assert_eq!(m.toggle_key, 45);
    assert_eq!(key_label(45), "Insert");
    assert_eq!(parse_key(&key_ini_name(45)), Some(45));

    // Row 1: Open Menu (Controller) cycles through all 5 combos cleanly.
    m.press(DOWN);
    assert_eq!(m.pad_combo, PadCombo::RbLeft);
    m.pad_combo = PadCombo::RbRight;
    m.press(RIGHT);
    assert_eq!(m.pad_combo, PadCombo::LbRb);
    m.press(ENTER);
    assert_eq!(m.pad_combo, PadCombo::LsRs);
    m.press(LEFT);
    assert_eq!(m.pad_combo, PadCombo::LbRb);
    assert_eq!(PadCombo::parse(m.pad_combo.ini_value()), PadCombo::LbRb);

    // Settings row 0: Menu Scale cycles Small / Standard / Large and persists as MenuScale.
    use crate::menu::MenuScale;
    m.page = SETTINGS_PAGE;
    m.row = 0;
    assert_eq!(m.row_view(0).label, "Menu Scale");
    assert_eq!(m.menu_scale, MenuScale::Standard);
    m.press(RIGHT);
    assert_eq!(m.menu_scale, MenuScale::Large);
    m.press(LEFT);
    m.press(LEFT);
    assert_eq!(m.menu_scale, MenuScale::Small);
    let mut ini = String::new();
    crate::core::tab::Tab::save(&crate::tabs::settings::TAB, &m, &mut ini);
    assert!(ini.contains("MenuScale = Small"), "{ini}");
    let path = std::env::temp_dir().join(format!("modmenu-scale-{}.ini", std::process::id()));
    std::fs::write(&path, &ini).unwrap();
    assert_eq!(crate::ini::menu_scale(&path), MenuScale::Small);
    std::fs::write(&path, "[ModMenu]\r\nMenuScale = large\r\n").unwrap();
    assert_eq!(crate::ini::menu_scale(&path), MenuScale::Large);
    std::fs::write(&path, "[ModMenu]\r\nMenuScale = bogus\r\n").unwrap();
    assert_eq!(crate::ini::menu_scale(&path), MenuScale::Standard);
    let _ = std::fs::remove_file(&path);
    assert_eq!(
        Fav::decode("row:Settings.MenuScale"),
        Some(Fav::Row(crate::tabs::settings::SETTINGS_MENU_SCALE))
    );
}
#[test]
fn language_and_button_icons_settings_cycle_and_persist() {
    use crate::core::tab::Widget;
    use crate::i18n::{ButtonIcons, Language};
    let mut m = Menu::fake();
    m.page = SETTINGS_PAGE;
    m.row = 1;
    assert_eq!(m.row_view(1).label, "Language");
    assert!(matches!(&m.row_view(1).widget, Widget::Choice { text } if text == "English"));
    // 17 languages in screenshot order, each shown in its own name.
    let mut seen = Vec::new();
    for _ in 0..17 {
        seen.push(m.language.native_name().to_string());
        m.press(RIGHT);
        assert!(m.tabs.settings.dirty);
    }
    assert_eq!(m.language, Language::En);
    assert_eq!(
        seen,
        Language::ALL.map(|l| l.native_name().to_string()).to_vec()
    );
    m.press(LEFT);
    assert_eq!(m.language, Language::ZhTw);
    assert!(matches!(&m.row_view(1).widget, Widget::Choice { text } if text == "繁體中文"));
    m.tabs.settings.dirty = false;
    // Pick German by cycling from English (En -> Ar -> De).
    m.language = Language::En;
    m.press(RIGHT);
    m.press(RIGHT);
    assert_eq!(m.language, Language::De);
    assert!(matches!(&m.row_view(1).widget, Widget::Choice { text } if text == "Deutsch"));

    m.row = 2;
    assert_eq!(m.row_view(2).label, "Button Icons");
    assert!(matches!(&m.row_view(2).widget, Widget::Choice { text } if text == "Auto"));
    m.press(RIGHT);
    assert_eq!(m.button_icons, ButtonIcons::Xbox);
    m.press(RIGHT);
    assert_eq!(m.button_icons, ButtonIcons::PlayStation);
    assert_eq!(m.pad_style(), crate::i18n::PadStyle::PlayStation);
    m.press(RIGHT);
    assert_eq!(m.button_icons, ButtonIcons::Auto);
    m.button_icons = ButtonIcons::PlayStation;
    m.tabs.settings.dirty = true;

    let mut ini = String::new();
    crate::core::tab::Tab::save(&crate::tabs::settings::TAB, &m, &mut ini);
    assert!(ini.contains("Language = de"), "{ini}");
    assert!(ini.contains("ButtonIcons = PlayStation"), "{ini}");
    let path = std::env::temp_dir().join(format!("modmenu-i18n-{}.ini", std::process::id()));
    std::fs::write(&path, &ini).unwrap();
    let mut loaded = Menu::fake();
    crate::core::tab::Tab::load(&crate::tabs::settings::TAB, &mut loaded, &path);
    assert_eq!(loaded.language, Language::De);
    assert_eq!(loaded.button_icons, ButtonIcons::PlayStation);
    std::fs::write(&path, "[ModMenu]\r\nLanguage = ja\r\nButtonIcons = xbox\r\n").unwrap();
    assert_eq!(crate::ini::language(&path), Language::Ja);
    assert_eq!(crate::ini::button_icons(&path), ButtonIcons::Xbox);
    std::fs::write(&path, "[ModMenu]\r\nLanguage = bogus\r\nButtonIcons = bogus\r\n").unwrap();
    assert_eq!(crate::ini::language(&path), Language::En);
    assert_eq!(crate::ini::button_icons(&path), ButtonIcons::Auto);
    std::fs::write(&path, "[ModMenu]\r\nLanguage = pt-BR\r\nButtonIcons = ps5\r\n").unwrap();
    assert_eq!(crate::ini::language(&path), Language::PtBr);
    assert_eq!(crate::ini::button_icons(&path), ButtonIcons::PlayStation);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn reset_to_defaults_needs_confirmation() {
    use crate::menu::MenuScale;
    use crate::pad::PadCombo;
    let mut m = Menu::fake();
    m.page = SETTINGS_PAGE;
    assert_eq!(m.count(), 7);
    assert_eq!(m.row_view(1).label, "Language");
    assert_eq!(m.row_view(2).label, "Button Icons");
    assert_eq!(m.row_view(3).label, "Remember Options");
    assert_eq!(m.row_view(4).label, "Presets");
    assert_eq!(m.row_view(5).label, "Keyboard Shortcuts");
    assert_eq!(m.row_view(6).label, "Reset to Defaults");
    m.menu_scale = MenuScale::Large;
    m.language = crate::i18n::Language::Ja;
    m.button_icons = crate::i18n::ButtonIcons::PlayStation;
    m.remember_options = false;
    m.toggle_key = 45;
    m.pad_combo = PadCombo::LbRb;
    m.row = 6;
    assert_eq!(m.row_view(6).label, "Reset to Defaults");
    assert!(m.fav_target_at(6).is_none());
    m.press(ENTER); // arms only
    assert_eq!(m.menu_scale, MenuScale::Large);
    assert!(matches!(m.row_view(6).widget, crate::core::tab::Widget::Action { verb } if verb.contains("reset everything")));
    // The confirming press runs reset_everything on the real ini (DIR); tests must not wipe it.
    assert!(crate::tabs::settings::reset_everything(&mut m, None));
    assert_eq!(m.menu_scale, MenuScale::Standard);
    assert_eq!(m.language, crate::i18n::Language::En);
    assert_eq!(m.button_icons, crate::i18n::ButtonIcons::Auto);
    assert!(m.remember_options);
    assert_eq!(m.toggle_key, 113);
    assert_eq!(m.pad_combo, PadCombo::RbLeft);
    // The ini is rewritten empty by the reset, so nothing is left dirty.
    assert!(!m.tabs.settings.dirty);
}
#[test]
fn settings_page_order_and_keyboard_shortcuts_inside_settings() {
    use crate::core::tab::{Parent, Tab, Widget};
    let tab = &crate::tabs::settings::TAB;
    let mut m = Menu::fake();
    let home: Vec<&str> = (0..m.home_count()).map(|r| m.home_name(r)).collect();
    assert!(!home.contains(&"Keyboard Shortcuts"), "{home:?}");
    assert_eq!(home.last().copied(), Some("Settings"));
    assert_eq!(m.home_menu_start(), home.len() - 1);

    m.page = SETTINGS_PAGE;
    assert_eq!(m.count(), 7);
    let labels: Vec<String> = (0..m.count()).map(|r| m.row_view(r).label).collect();
    assert_eq!(
        labels,
        [
            "Menu Scale",
            "Language",
            "Button Icons",
            "Remember Options",
            "Presets",
            "Keyboard Shortcuts",
            "Reset to Defaults"
        ]
    );
    assert!(matches!(m.row_view(1).widget, Widget::Choice { .. }));
    assert!(matches!(m.row_view(2).widget, Widget::Choice { .. }));
    assert!(matches!(m.row_view(3).widget, Widget::Switch { on: true }));
    assert!(matches!(m.row_view(4).widget, Widget::Link));
    assert!(matches!(m.row_view(5).widget, Widget::Link));
    assert!(matches!(m.row_view(6).widget, Widget::Action { .. }));
    assert_eq!(
        m.fav_target_at(0),
        Some(Fav::Row(crate::tabs::settings::SETTINGS_MENU_SCALE))
    );
    for row in 1..7 {
        assert!(m.fav_target_at(row).is_none(), "row {row}");
    }
    // Remember Options has a stable non-MAX render index for its switch knob.
    assert_eq!(m.index(3), crate::tabs::settings::SETTINGS_REMEMBER_OPTIONS);

    // Keyboard Shortcuts link opens the existing Keyboard Shortcuts page; Back returns to its row.
    m.row = 5;
    m.press(ENTER);
    assert_eq!(m.page, crate::tabs::settings::BINDS_PAGE);
    m.press(BACK);
    assert_eq!((m.page, m.row), (SETTINGS_PAGE, 5));
    // Parent fallback (no nav history) matches the link rows.
    assert_eq!(
        tab.parent(&m, 1),
        Parent::Local { page: 0, row: 5 }
    );
    assert_eq!(
        tab.parent(&m, 2),
        Parent::Local { page: 0, row: 4 }
    );
    // Presets link opens the Presets page and Back returns to its row.
    m.row = 4;
    m.press(ENTER);
    assert_eq!(m.page, crate::tabs::settings::PRESETS_PAGE);
    m.press(BACK);
    assert_eq!((m.page, m.row), (SETTINGS_PAGE, 4));

    // Old "Keybinds" favorite identity of the Keyboard Shortcuts page still opens it.
    assert_eq!(tab.page_key_name(1), "Keybinds");
    let token = Fav::Page(crate::tabs::settings::BINDS_PAGE).encode().unwrap();
    assert!(token.starts_with("section:settings."), "{token}");
    assert_eq!(
        Fav::decode(&token),
        Some(Fav::Page(crate::tabs::settings::BINDS_PAGE))
    );
    let mut fav = Menu::fake();
    fav.favorites = vec![Fav::Page(crate::tabs::settings::BINDS_PAGE)];
    fav.page = FAV_PAGE;
    fav.row = 0;
    fav.press(ENTER);
    assert_eq!(fav.page, crate::tabs::settings::BINDS_PAGE);
    fav.press(BACK);
    assert_eq!((fav.page, fav.row), (FAV_PAGE, 0));
    // With no navigation history, Back uses parent() and lands on the Keyboard Shortcuts row.
    fav.nav.clear();
    fav.page = crate::tabs::settings::BINDS_PAGE;
    fav.row = 0;
    fav.press(BACK);
    assert_eq!((fav.page, fav.row), (SETTINGS_PAGE, 5));
}

#[test]
fn reset_everything_restores_all_tabs_and_backs_up_ini() {
    use crate::tabs::player::*;
    use crate::tabs::weapons::{OPT_ENDLESS_AMMO, OPT_AUTO_SUPPRESSOR};
    let dir = std::env::temp_dir().join(format!("modmenu-reset-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ini = dir.join("ModMenu.ini");
    std::fs::write(&ini, "[ModMenu]\r\nMenuScale = Large\r\nFavorites = page:Settings\r\n[Weapons]\r\nEndlessAmmo = 1\r\n").unwrap();
    let defaults = Menu::fake();
    let mut m = Menu::fake();
    m.menu_scale = crate::menu::MenuScale::Large;
    m.language = crate::i18n::Language::De;
    m.button_icons = crate::i18n::ButtonIcons::PlayStation;
    m.remember_options = false;
    m.toggle_key = 45;
    m.pad_combo = crate::pad::PadCombo::LbRb;
    m.favorites = vec![Fav::Page(SETTINGS_PAGE), Fav::Row(PLAYER_INVINCIBLE)];
    m.fav_dirty = true;
    m.tabs.weapons.set(OPT_ENDLESS_AMMO, 1.0);
    m.tabs.weapons.set(OPT_AUTO_SUPPRESSOR, 0.0);
    m.tabs.player.values[PLAYER_INVINCIBLE] = Some(1.);
    m.tabs.player.values[LAUNCH_UP] = Some(1.); // one-shot row: must not be touched/run
    m.load_binds(vec![(Fav::Row(PLAYER_INVINCIBLE).encode().unwrap(), "key:G".into())]);
    assert!(!m.binds.rows.is_empty());
    assert!(crate::tabs::settings::reset_everything(&mut m, Some(&ini)));
    assert_eq!(m.menu_scale, defaults.menu_scale);
    assert_eq!(m.language, defaults.language);
    assert_eq!(m.button_icons, defaults.button_icons);
    assert!(m.remember_options, "reset sets Remember Options back ON");
    assert_eq!(m.toggle_key, defaults.toggle_key);
    assert_eq!(m.pad_combo, defaults.pad_combo);
    assert!(m.favorites.is_empty() && !m.fav_dirty);
    assert!(m.binds.rows.is_empty());
    assert_eq!(m.tabs.weapons.values, defaults.tabs.weapons.values);
    assert_eq!(m.tabs.player.values[PLAYER_INVINCIBLE], defaults.tabs.player.values[PLAYER_INVINCIBLE]);
    assert_eq!(m.tabs.player.values[LAUNCH_UP], Some(1.), "one-shot rows are not run or reset");
    assert!(!crate::tabs::any_dirty(&m));
    let reset_text = std::fs::read_to_string(&ini).unwrap();
    assert!(!reset_text.is_empty(), "reset leaves a self-describing header, never a 0-byte file");
    assert!(reset_text.contains("reset to defaults"), "{reset_text}");
    assert!(!reset_text.contains("MenuScale") && !reset_text.contains("EndlessAmmo"), "{reset_text}");
    let bak = std::fs::read_to_string(dir.join("ModMenu.ini.before-reset.bak")).unwrap();
    assert!(bak.contains("MenuScale = Large") && bak.contains("EndlessAmmo"), "{bak}");
    // Reloading the reset ini gives the same defaults.
    let mut re = Menu::fake();
    for tab in crate::tabs::TABS {
        tab.load(&mut re, &ini);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn repeated_reset_never_overwrites_a_good_settings_backup() {
    let dir = std::env::temp_dir().join(format!("modmenu-reset-backup-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ini = dir.join("ModMenu.ini");
    std::fs::write(&ini, "[ModMenu]\r\nMenuScale = Large\r\n").unwrap();
    assert!(crate::tabs::settings::reset_everything(&mut Menu::fake(), Some(&ini)));
    let primary = dir.join("ModMenu.ini.before-reset.bak");
    assert!(std::fs::read_to_string(&primary).unwrap().contains("MenuScale = Large"));
    // Resetting again while the ini is only the reset header keeps the good backup.
    assert!(crate::tabs::settings::reset_everything(&mut Menu::fake(), Some(&ini)));
    assert!(std::fs::read_to_string(&primary).unwrap().contains("MenuScale = Large"));
    assert!(!dir.join("ModMenu.ini.before-reset.1.bak").exists());
    // New settings written later are backed up to a numbered file, never over the primary.
    std::fs::write(&ini, "[Weapons]\r\nEndlessAmmo = 1\r\n").unwrap();
    assert!(crate::tabs::settings::reset_everything(&mut Menu::fake(), Some(&ini)));
    assert!(std::fs::read_to_string(&primary).unwrap().contains("MenuScale = Large"));
    let numbered = dir.join("ModMenu.ini.before-reset.1.bak");
    assert!(std::fs::read_to_string(&numbered).unwrap().contains("EndlessAmmo = 1"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn player_reset_defaults_restores_every_resettable_row() {
    use crate::core::tab::Tab;
    use crate::tabs::player::*;
    let defaults = Menu::fake();
    let mut m = Menu::fake();
    let rows: Vec<usize> = (0..ROW_COUNT).filter(|&i| is_resettable_row(i)).collect();
    assert!(rows.contains(&LONG_GUNS_ROW));
    assert!(rows.contains(&SPECIAL_ABILITY));
    for &i in &rows {
        let d = defaults.tabs.player.values[i].expect("resettable row has default");
        m.tabs.player.values[i] = Some(if d == 0.0 { 1.0 } else { d + 1.0 });
    }
    m.tabs.player.values[LONG_GUNS_ROW] = Some(1.0);
    m.tabs.player.values[SPECIAL_ABILITY] = Some(1.0);
    crate::tabs::player::TAB.reset_defaults(&mut m);
    assert_eq!(m.tabs.player.values[LONG_GUNS_ROW], Some(0.0));
    assert_eq!(m.tabs.player.values[SPECIAL_ABILITY], Some(0.0));
    for &i in &rows {
        assert_eq!(
            m.tabs.player.values[i], defaults.tabs.player.values[i],
            "player row {i} ({})",
            ROWS[i].0
        );
    }
}

#[test]
fn reset_everything_preserves_story_outfit_memory() {
    let dir = std::env::temp_dir().join(format!("modmenu-reset-story-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ini = dir.join("ModMenu.ini");
    std::fs::write(
        &ini,
        "[ModMenu]\r\nMenuScale = Large\r\n[LongGunCarry]\r\nEnabled = 1\r\n[StoryOutfit]\r\nJason = 0x1234ABCD\r\nLucia = 0xCAFEBABE\r\nJasonCaptured = 1\r\nLuciaLook = 0x44E21C906324C736,0x1234000000EAF759\r\nJasonFullLook = 0x44E21C907F78BCDD,0x44E21C90F2180BBE\r\nJasonVisibleLook = 0x1D4C528A7F78BCDD,0xD7C6BADDF2180BBE\r\nJasonHair = 0x44E21C906324C736\r\n",
    )
    .unwrap();
    let mut m = Menu::fake();
    assert!(crate::tabs::settings::reset_everything(&mut m, Some(&ini)));
    let text = std::fs::read_to_string(&ini).unwrap();
    assert!(text.contains("[StoryOutfit]"), "{text}");
    assert!(text.contains("Jason = 0x1234ABCD"), "{text}");
    assert!(text.contains("Lucia = 0xCAFEBABE"), "{text}");
    assert!(text.contains("JasonCaptured = 1"), "{text}");
    assert!(text.contains("LuciaLook = 0x44E21C906324C736,0x1234000000EAF759"), "{text}");
    assert!(text.contains("JasonFullLook = 0x44E21C907F78BCDD,0x44E21C90F2180BBE"), "{text}");
    assert!(text.contains("JasonVisibleLook = 0x1D4C528A7F78BCDD,0xD7C6BADDF2180BBE"), "{text}");
    assert!(text.contains("JasonHair = 0x44E21C906324C736"), "{text}");
    assert!(!text.contains("MenuScale") && !text.contains("LongGunCarry"), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reset_everything_returns_every_persisted_key_to_default() {
    use crate::tabs::player::*;
    use crate::tabs::weapons::{is_persisted as weapon_persisted, OPT_COUNT, OPT_FINISH};

    let dir = std::env::temp_dir().join(format!("modmenu-reset-all-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ini = dir.join("ModMenu.ini");
    std::fs::write(
        &ini,
        "[ModMenu]\r\n\
MenuScale = Large\r\n\
Language = de\r\n\
ButtonIcons = playstation\r\n\
ToggleKey = G\r\n\
ControllerOpen = LbRb\r\n\
Favorites = page:Settings\r\n\
[Keybinds]\r\n\
row:Player.Invincible = key:G\r\n\
[FirstPerson]\r\n\
Enabled = true\r\n\
InVehicles = true\r\n\
[Weapons]\r\n\
FullyKitted = true\r\n\
Finish = 3\r\n\
EndlessAmmo = true\r\n\
NoReload = true\r\n\
ExplosiveRounds = true\r\n\
IncendiaryRounds = true\r\n\
OneShotTakedown = true\r\n\
MeleeBoost = true\r\n\
WarpShot = true\r\n\
AutoSuppressor = true\r\n\
WeaponsAnywhere = true\r\n\
[Vehicles]\r\n\
SpawnInside = 0\r\n\
NoVehicleDamage = 1\r\n\
AutoRepair = 1\r\n\
KeepClean = 1\r\n\
KeepEngineRunning = 1\r\n\
NoVehicleGravity = 1\r\n\
[Teleport]\r\n\
Locations = 2|1,1,2,3|2,2,3,4\r\n\
[World]\r\n\
Traffic = 0\r\n\
People = 0\r\n\
EspEnabled = 1\r\n\
EspShow = 0\r\n\
EspRange = 0\r\n\
EspHealthBar = 0\r\n\
EspLabels = 0\r\n\
EspColour = 1\r\n\
[Animations]\r\n\
Loop = 0\r\n\
UpperBody = 1\r\n\
StopWhenMoving = 0\r\n",
    )
    .unwrap();

    let defaults = Menu::fake();
    let mut m = Menu::fake();
    let mut order: Vec<usize> = (0..crate::tabs::TABS.len()).collect();
    order.sort_by_key(|&i| crate::tabs::TABS[i].load_priority());
    for &i in &order {
        if crate::tabs::TABS[i].id() != "player" {
            crate::tabs::TABS[i].load(&mut m, &ini);
        }
    }
    // Player persisted rows and the module-config sections exposed by the Player tab.
    let persisted_rows: Vec<usize> =
        (0..ROW_COUNT).filter(|&i| is_resettable_row(i)).collect();
    for &i in &persisted_rows {
        let default = defaults.tabs.player.values[i].expect("persisted row has a default");
        let non_default = match i {
            RUN_SPEED => 1.1,
            OPACITY => 33.0,
            PLAYER_WANTED_LEVEL => 4.0,
            JUMP_HEIGHT => 12.0,
            _ if default == 0.0 => 1.0,
            _ => default + 1.0,
        };
        m.tabs.player.values[i] = Some(non_default);
    }
    m.tabs.player.values[ADD_CASH] = Some(1_000.0);
    m.tabs.player.dirty.fill(Some(1.0));
    m.load_binds(vec![(
        Fav::Row(PLAYER_INVINCIBLE).encode().unwrap(),
        "key:G".into(),
    )]);

    assert!(crate::tabs::settings::reset_everything(&mut m, Some(&ini)));

    // Every persisted key of every tab is back to its default and switches are off.
    assert_eq!(m.menu_scale, defaults.menu_scale);
    assert_eq!(m.language, defaults.language);
    assert_eq!(m.button_icons, defaults.button_icons);
    assert_eq!(m.toggle_key, defaults.toggle_key);
    assert_eq!(m.pad_combo, defaults.pad_combo);
    assert!(m.favorites.is_empty() && m.binds.rows.is_empty());
    for &i in &persisted_rows {
        assert_eq!(
            m.tabs.player.values[i], defaults.tabs.player.values[i],
            "player persisted row {i} ({})",
            ROWS[i].0
        );
    }
    assert_eq!(m.tabs.player.values[LONG_GUNS_ROW], Some(0.0));
    assert_eq!(m.tabs.player.values[SPECIAL_ABILITY], Some(0.0));
    assert_eq!(m.tabs.player.values[EVERYONE_IGNORES], Some(0.0));
    assert_eq!(m.tabs.player.values[JUMP_HEIGHT], Some(5.0));
    assert_eq!(m.tabs.player.values[EXPLOSIVE_LANDING], Some(0.0));
    assert_eq!(m.tabs.player.values[UNDRESS_ROW], Some(0.0));
    assert_eq!(m.tabs.player.values[NO_HAT_ROW], Some(0.0));
    assert_eq!(m.tabs.player.values[NO_GLASSES_ROW], Some(0.0));
    assert_eq!(m.tabs.player.values[INCLUDE_NPCS_ROW], Some(0.0));
    assert_eq!(m.tabs.player.values[FIRST_PERSON_ENABLED], Some(0.0));
    assert_eq!(m.tabs.player.values[FIRST_PERSON_IN_VEHICLES], Some(0.0));
    assert_eq!(m.tabs.player.values[0], Some(0.0), "Freecam Active off");
    assert_eq!(m.tabs.player.values[ADD_CASH], Some(10_000.0));
    for opt in 0..OPT_COUNT {
        if weapon_persisted(opt) {
            assert_eq!(
                m.tabs.weapons.values[opt], defaults.tabs.weapons.values[opt],
                "weapon option {opt}"
            );
        }
    }
    assert_eq!(m.tabs.weapons.values[OPT_FINISH], 0.0);
    assert_eq!(m.tabs.weapons.values[OPT_COUNT - 2], 0.0, "Auto Suppressor off");
    assert_eq!(m.tabs.vehicles, defaults.tabs.vehicles);
    assert_eq!(m.tabs.teleport, defaults.tabs.teleport);
    assert!(m.tabs.world == defaults.tabs.world, "world reset state differs from defaults");
    assert_eq!(m.tabs.animations, defaults.tabs.animations);
    assert!(m.tabs.search == defaults.tabs.search, "search state differs from defaults");
    assert_eq!(m.tabs.favorites, defaults.tabs.favorites);
    assert_eq!(m.tabs.settings, defaults.tabs.settings);
    assert!(!crate::tabs::any_dirty(&m));
    let reset_text = std::fs::read_to_string(&ini).unwrap();
    assert!(reset_text.contains("reset to defaults"), "{reset_text}");
    assert!(!reset_text.contains("MenuScale") && !reset_text.contains("Language"), "{reset_text}");

    // Reloading the reset ini reproduces the defaults for every tab.
    let mut reloaded = Menu::fake();
    for i in order {
        crate::tabs::TABS[i].load(&mut reloaded, &ini);
    }
    assert_eq!(reloaded.tabs.player.values, defaults.tabs.player.values);
    assert_eq!(reloaded.tabs.weapons.values, defaults.tabs.weapons.values);
    assert_eq!(reloaded.tabs.vehicles.values, defaults.tabs.vehicles.values);
    assert!(reloaded.tabs.world == defaults.tabs.world, "reloaded world differs");
    assert_eq!(reloaded.tabs.animations, defaults.tabs.animations);
    assert_eq!(reloaded.tabs.teleport, defaults.tabs.teleport);
    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn menu_scale_factors_and_fit() {
    use crate::menu::{MenuScale, STANDARD_FACTOR};
    assert_eq!(STANDARD_FACTOR, 0.70);
    assert_eq!(MenuScale::default(), MenuScale::Standard);
    assert!((MenuScale::Standard.factor() - 0.70).abs() < 1e-6);
    assert!((MenuScale::Small.factor() - 0.595).abs() < 1e-6);
    assert!((MenuScale::Large.factor() - 0.84).abs() < 1e-6);
    // 1080p: factors apply directly; the menu always stays inside a small window.
    let w = crate::window::menu_scale;
    assert!((w(1., MenuScale::Large, 1920., 1080., 560.) - 0.84).abs() < 1e-6);
    let tiny = w(0.5, MenuScale::Large, 400., 300., 560.);
    assert!(tiny * crate::ui::W + 18. <= 400. && tiny * 560. + 45. <= 300.);
}
#[test]
fn pad_badge_glyphs_and_combos() {
    use crate::pad::PadCombo;
    use crate::ui::{PadGlyphKind, pad_badge_parts, pad_badge_width, pad_glyph_kind};

    // Every combo badge splits into two glyphs joined by a small plus.
    for (combo, parts) in [
        (PadCombo::RbRight, ["RB", "Right"]),
        (PadCombo::LbRb, ["LB", "RB"]),
        (PadCombo::LsRs, ["LS", "RS"]),
        (PadCombo::RbLeft, ["RB", "Left"]),
    ] {
        assert_eq!(pad_badge_parts(combo.badge()), parts);
        let glyphs = pad_badge_width(parts[0]) + pad_badge_width(parts[1]);
        assert_eq!(pad_badge_width(combo.badge()), glyphs + 12.);
    }
    // Single glyph kinds by key name.
    assert_eq!(pad_glyph_kind("A"), PadGlyphKind::Circle);
    assert_eq!(pad_glyph_kind("RB"), PadGlyphKind::BumperRight);
    assert_eq!(pad_glyph_kind("LB"), PadGlyphKind::BumperLeft);
    assert_eq!(pad_glyph_kind("LS"), PadGlyphKind::StickLeft);
    assert_eq!(pad_glyph_kind("RS"), PadGlyphKind::StickRight);
    assert_eq!(pad_glyph_kind("Right"), PadGlyphKind::DpadRight);
    assert_eq!(pad_glyph_kind("Left"), PadGlyphKind::DpadLeft);
    assert_eq!(pad_glyph_kind("Enter"), PadGlyphKind::Keycap);
    assert_eq!(pad_glyph_kind("Backspace"), PadGlyphKind::Keycap);
    assert_eq!(pad_badge_width("A"), 20.);
    assert_eq!(pad_badge_width("RB"), 30.);
    assert_eq!(pad_badge_width("LS"), 21.);
}
#[test]
fn controller_and_input_blocking() {
    use crate::{
        input_block::{XInputGamepad, filter_key_for_game, filter_pad_for_game},
        pad::{BTN_A, BTN_B, BTN_DPAD_RIGHT, BTN_DPAD_UP, BTN_RB, BTN_RIGHT_THUMB, BTN_X, BTN_Y, PadCombo, PadTracker},
    };

    // RB + Right triggers toggle without leaking a stray RIGHT direction.
    let mut tracker = PadTracker::default();
    let combo_pad = XInputGamepad {
        buttons: BTN_RB | BTN_DPAD_RIGHT,
        ..Default::default()
    };
    let ev = tracker.update(combo_pad, PadCombo::RbRight, 100);
    assert!(ev.toggle);
    assert!(ev.keys.is_empty());

    // Releasing RB while still holding Right stays blocked until Right is released.
    let still_right = XInputGamepad {
        buttons: BTN_DPAD_RIGHT,
        ..Default::default()
    };
    let ev = tracker.update(still_right, PadCombo::RbRight, 200);
    assert!(!ev.toggle);
    assert!(ev.keys.is_empty());

    // X is reserved. Only Y toggles a favorite.
    let _ = tracker.update(XInputGamepad::default(), PadCombo::RbRight, 250);
    let nav = XInputGamepad {
        buttons: BTN_DPAD_UP | BTN_A | BTN_B | BTN_Y,
        ..Default::default()
    };
    let ev = tracker.update(nav, PadCombo::RbRight, 300);
    assert_eq!(ev.keys, vec![UP, ENTER, BACK, FAV]);

    let mut m = Menu::fake();
    m.row = m.home_index("Player");
    for buttons in [BTN_X, BTN_Y] {
        let gp = XInputGamepad { buttons, ..Default::default() };
        for key in tracker.update(gp, PadCombo::RbRight, 350).keys { m.press(key); }
        assert_eq!(m.favorites.len(), usize::from(buttons == BTN_Y));
    }
    // Game input filter blocks controller buttons while menu is open
    // (except triggers and both stick axes) and holds sticky B on close.
    let mut sticky_pad = 0u16;
    let mut gp = XInputGamepad {
        buttons: BTN_B | BTN_DPAD_UP | BTN_RIGHT_THUMB,
        left_trigger: 200,
        right_trigger: 120,
        thumb_lx: 25000,
        thumb_ly: -25000,
        thumb_rx: 24000,
        thumb_ry: -24000,
    };
    filter_pad_for_game(&mut gp, true, &mut sticky_pad);
    assert_eq!(gp.buttons, 0); // D-pad and R3/L3 clicks stay blocked
    assert_eq!(gp.left_trigger, 200);
    assert_eq!(gp.right_trigger, 120);
    assert_eq!(gp.thumb_lx, 25000);
    assert_eq!(gp.thumb_ly, -25000);
    assert_eq!(gp.thumb_rx, 24000);
    assert_eq!(gp.thumb_ry, -24000);

    // Menu closes while B is still held -> B stays masked until released!
    let mut after_close = XInputGamepad {
        buttons: BTN_B,
        ..Default::default()
    };
    filter_pad_for_game(&mut after_close, false, &mut sticky_pad);
    assert_eq!(after_close.buttons, 0);

    // Release B, then press B again -> reaches game normally!
    let mut released = XInputGamepad::default();
    filter_pad_for_game(&mut released, false, &mut sticky_pad);
    assert_eq!(sticky_pad, 0);
    let mut fresh = XInputGamepad {
        buttons: BTN_B,
        ..Default::default()
    };
    filter_pad_for_game(&mut fresh, false, &mut sticky_pad);
    assert_eq!(fresh.buttons, BTN_B);

    // Keyboard filter blocks W (87) while open and keeps sticky W hidden until released.
    let mut sticky_keys = [0u64; 4];
    assert_eq!(filter_key_for_game(87, -32768, true, &mut sticky_keys), 0);
    assert_eq!(filter_key_for_game(87, -32768, false, &mut sticky_keys), 0);
    assert_eq!(filter_key_for_game(87, 0, false, &mut sticky_keys), 0);
    assert_eq!(
        filter_key_for_game(87, -32768, false, &mut sticky_keys),
        -32768
    );
}
#[test]
fn left_stick_does_not_navigate_menu_and_dpad_does() {
    use crate::{
        input_block::XInputGamepad,
        keys::DOWN,
        pad::{BTN_DPAD_DOWN, BTN_DPAD_RIGHT, PadCombo, PadTracker},
    };
    let mut tracker = PadTracker::default();
    let stick = XInputGamepad {
        thumb_lx: 30000,
        thumb_ly: -30000,
        ..Default::default()
    };
    // Left stick alone (including hold/repeat time) emits no menu keys.
    assert!(tracker.update(stick, PadCombo::RbRight, 100).keys.is_empty());
    assert!(tracker.update(stick, PadCombo::RbRight, 1000).keys.is_empty());
    let mut tracker = PadTracker::default();
    tracker.reset_menu_edges(stick, PadCombo::RbRight);
    assert!(tracker.update(stick, PadCombo::RbRight, 1100).keys.is_empty());

    // Menu selection stays put on left-stick input; D-pad down moves it.
    let mut m = Menu::fake();
    crate::tabs::init_menu(&mut m);
    m.page = crate::tabs::WORLD_BASE;
    m.row = 0;
    for now in [100u64, 1000] {
        for k in tracker.update(stick, PadCombo::RbRight, now).keys {
            m.press(k);
        }
    }
    assert_eq!(m.row, 0);
    let _ = tracker.update(XInputGamepad::default(), PadCombo::RbRight, 1100);
    let ev = tracker.update(
        XInputGamepad {
            buttons: BTN_DPAD_DOWN,
            ..Default::default()
        },
        PadCombo::RbRight,
        1200,
    );
    assert_eq!(ev.keys, vec![DOWN]);
    for k in ev.keys {
        m.press(k);
    }
    assert_eq!(m.row, 1);
    let _ = tracker.update(XInputGamepad::default(), PadCombo::RbRight, 1300);
    let ev = tracker.update(
        XInputGamepad {
            buttons: BTN_DPAD_RIGHT,
            ..Default::default()
        },
        PadCombo::RbRight,
        1400,
    );
    assert_eq!(ev.keys, vec![crate::keys::RIGHT]);
}
#[cfg(feature = "soundtest")]
#[test]
fn sound_test_page() {
    use crate::sound::decide_cue;
    use crate::tabs::soundtest::{Candidate, FIXED_CANDIDATES, SOUND_TEST_PAGE};
    let mut m = Menu::fake();
    m.init_sound_test();
    assert_eq!(m.count(), m.home_index("Sound Test") + 1);

    // Up from row 0 wraps to Sound Test after Settings.
    m.press(UP);
    assert_eq!(m.row, m.home_index("Sound Test"));
    m.press(ENTER);
    assert_eq!(m.page, SOUND_TEST_PAGE);
    assert_eq!(m.count(), 8);

    // Move to row 3 and check Enter reports the 4th fixed candidate.
    for _ in 0..3 {
        m.press(DOWN);
    }
    let cand = m.sound_test_trigger(ENTER).unwrap();
    assert_eq!(cand, FIXED_CANDIDATES[3]);
    assert_eq!(cand.label(), "Sound 4");
    assert_eq!(m.sound_test_trigger(LEFT), None);

    // Pressing Enter on Sound Test page does not emit a separate menu cue.
    let before = m.clone();
    let closed = m.press(ENTER);
    assert_eq!(decide_cue(ENTER, 113, &before, &m, closed), None);

    // Syncing captured pairs adds Menu 1.. and dedupes.
    let cap = [
        Candidate { sound: 0x11111111, set: 0x22222222, captured: true, slot: 1 },
        Candidate { sound: 0x33333333, set: 0x44444444, captured: true, slot: 2 },
    ];
    m.sync_captured(&cap);
    m.sync_captured(&cap);
    assert_eq!(m.count(), 10);
    m.row = 8;
    let c = m.sound_test_trigger(ENTER).unwrap();
    assert_eq!(c, cap[0]);
    assert_eq!(c.label(), "Menu 1");
}

#[test]
fn default_fov_is_70() {
    let def = crate::freecam::config::Config::default();
    assert_eq!(def.fov_deg, Some(70.0));
    let (parsed, warnings) =
        crate::freecam::config::parse_ini(crate::freecam::config::DEFAULT_INI_CONTENT);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(parsed.fov_deg, Some(70.0));
    let (fallback, bad_w) = crate::freecam::config::parse_ini("Fov = 999\n");
    assert_eq!(bad_w.len(), 1);
    assert_eq!(fallback.fov_deg, Some(70.0));
    assert_eq!(Menu::fake().tabs.player.values[6], Some(70.));
}

#[test]
fn ini_import_drops_toggle_keys_and_preserves_values() {
    let dir = std::env::current_dir()
        .unwrap()
        .join(format!("target/test-import-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let modmenu_ini = dir.join("ModMenu.ini");
    let old_freecam = dir.join("Freecam.ini");
    let old_longgun = dir.join("LongGunCarry.ini");
    let old_clothing = dir.join("ClothingHider.ini");

    let freecam_src = "\
[Controls]\r\n\
ToggleKey = F11\r\n\
MoveUpKey = PageUp\r\n\
MoveDownKey = PageDown, C\r\n\
[Camera]\r\n\
Fov = 70 ; user fov\r\n\
BaseSpeed = 12.5\r\n\
[Look]\r\n\
InvertY = true\r\n\
[Features]\r\n\
HairFix = false\r\n";
    let longgun_src = "[LongGunCarry]\r\nEnabled = 0\r\nToggleKey = F4\r\n";
    let clothing_src = "\
[ClothingHider]\r\n\
Enabled = 1\r\n\
ToggleKey = F3\r\n\
HideHat = 1\r\n\
HideGlasses = 0\r\n\
Hats = 0\r\n\
Necklaces = 1\r\n\
OtherClothing = 0\r\n\
ExtraCategoryHashes = 0x12345678\r\n";

    std::fs::write(&old_freecam, freecam_src).unwrap();
    std::fs::write(&old_longgun, longgun_src).unwrap();
    std::fs::write(&old_clothing, clothing_src).unwrap();

    // Existing [ModMenu] section stays intact while missing mod sections import once.
    assert_eq!(toggle(&modmenu_ini).unwrap(), 113);

    let (fc_body, fc_src) = ensure_section(
        &modmenu_ini,
        "Freecam",
        Some(&old_freecam),
        crate::freecam::config::DEFAULT_INI_CONTENT,
        &["ToggleKey"],
    )
    .unwrap();
    assert_eq!(fc_src, SectionSource::Imported);
    assert!(!fc_body.to_ascii_lowercase().contains("togglekey"));
    let (fc_cfg, fc_w) = crate::freecam::config::parse_ini(&fc_body);
    assert_eq!(fc_cfg.fov_deg, Some(70.0));
    assert!((fc_cfg.base_speed - 12.5).abs() < 1e-9);
    assert_eq!(fc_cfg.move_up_keys, vec![0x21]);
    assert_eq!(fc_cfg.move_down_keys, vec![0x22, 0x43]);
    assert!(fc_cfg.invert_y);
    assert!(fc_cfg.hair_fix);
    assert!(fc_w.iter().any(|w| w.contains("HairFix") && w.contains("always ON")), "{fc_w:?}");

    let (lg_body, lg_src) = ensure_section(
        &modmenu_ini,
        "LongGunCarry",
        Some(&old_longgun),
        crate::longgun::config::DEFAULT_INI_CONTENT,
        &["ToggleKey"],
    )
    .unwrap();
    assert_eq!(lg_src, SectionSource::Imported);
    assert!(!lg_body.to_ascii_lowercase().contains("togglekey"));
    let (lg_cfg, lg_w) = crate::longgun::config::parse_ini(&lg_body);
    assert!(lg_w.is_empty(), "{lg_w:?}");
    assert!(!lg_cfg.enabled);

    let (ch_body, ch_src) = ensure_section(
        &modmenu_ini,
        "ClothingHider",
        Some(&old_clothing),
        crate::clothing::config::DEFAULT_INI_CONTENT,
        &["ToggleKey"],
    )
    .unwrap();
    assert_eq!(ch_src, SectionSource::Imported);
    assert!(!ch_body.to_ascii_lowercase().contains("togglekey"));
    let (ch_cfg, ch_w) = crate::clothing::config::parse_ini(&ch_body);
    assert!(ch_w.is_empty(), "{ch_w:?}");
    assert!(ch_cfg.enabled);
    assert!(ch_cfg.hide_hat);
    assert!(!ch_cfg.hide_glasses);
    assert!(!ch_cfg.hides(0x9925c067)); // Hats = 0
    assert!(ch_cfg.hides(0x284f1925)); // Necklaces = 1
    assert!(!ch_cfg.other);
    assert_eq!(ch_cfg.extra, vec![0x12345678]);

    // Old INI files remain untouched (read-only).
    assert_eq!(std::fs::read_to_string(&old_freecam).unwrap(), freecam_src);
    assert_eq!(std::fs::read_to_string(&old_longgun).unwrap(), longgun_src);
    assert_eq!(std::fs::read_to_string(&old_clothing).unwrap(), clothing_src);

    // ModMenu's own ToggleKey stays F2 and patching Fov = 85 is not overwritten on next start.
    assert_eq!(toggle(&modmenu_ini).unwrap(), 113);
    update(&modmenu_ini, |s| patch(s, "Freecam", "Fov", "85")).unwrap();
    let (fc_body2, fc_src2) = ensure_section(
        &modmenu_ini,
        "Freecam",
        Some(&old_freecam),
        crate::freecam::config::DEFAULT_INI_CONTENT,
        &["ToggleKey"],
    )
    .unwrap();
    assert_eq!(fc_src2, SectionSource::Existing);
    let (fc_cfg2, _fc_w2) = crate::freecam::config::parse_ini(&fc_body2);
    assert_eq!(fc_cfg2.fov_deg, Some(85.0));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ini_concurrent_access_no_deadlock() {
    use std::sync::Arc;
    let dir = std::env::temp_dir().join(format!("modmenu-conc-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ini_path = Arc::new(dir.join("ModMenu.ini"));

    let p1 = Arc::clone(&ini_path);
    let t1 = std::thread::spawn(move || {
        for _ in 0..20 {
            let k = toggle(&p1).unwrap();
            assert_eq!(k, 113);
            let _ = pad_combo(&p1);
        }
    });
    let p2 = Arc::clone(&ini_path);
    let t2 = std::thread::spawn(move || {
        for _ in 0..10 {
            let (body, _) = ensure_section(
                &p2,
                "Freecam",
                None,
                crate::freecam::config::DEFAULT_INI_CONTENT,
                &["ToggleKey"],
            )
            .unwrap();
            assert!(body.contains("Fov"));
        }
    });
    let p3 = Arc::clone(&ini_path);
    let t3 = std::thread::spawn(move || {
        for _ in 0..10 {
            let (body, _) = ensure_section(
                &p3,
                "LongGunCarry",
                None,
                crate::longgun::config::DEFAULT_INI_CONTENT,
                &["ToggleKey"],
            )
            .unwrap();
            assert!(body.contains("Enabled"));
        }
    });
    let p4 = Arc::clone(&ini_path);
    let t4 = std::thread::spawn(move || {
        for _ in 0..10 {
            let (body, _) = ensure_section(
                &p4,
                "ClothingHider",
                None,
                crate::clothing::config::DEFAULT_INI_CONTENT,
                &["ToggleKey"],
            )
            .unwrap();
            assert!(body.contains("HideHat"));
        }
    });
    t1.join().unwrap();
    t2.join().unwrap();
    t3.join().unwrap();
    t4.join().unwrap();

    let final_text = std::fs::read_to_string(&*ini_path).unwrap();
    assert!(final_text.contains("[ModMenu]"));
    assert!(final_text.contains("[Freecam]"));
    assert!(final_text.contains("[LongGunCarry]"));
    assert!(final_text.contains("[ClothingHider]"));
    assert_eq!(toggle(&ini_path).unwrap(), 113);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn toggle_key_f12_falls_back_to_f2() {
    use super::keys::{DEFAULT_TOGGLE, F12, usable_toggle_key};
    // F12 parses and round-trips, but at runtime it falls back to F2.
    assert_eq!(parse_key("F12"), Some(F12));
    assert_eq!(key_ini_name(F12), "F12");
    assert_eq!(usable_toggle_key(F12), DEFAULT_TOGGLE);
    assert_eq!(key_label(usable_toggle_key(F12)), "F2");
    // Every other valid key is kept as-is (including F2 and F11).
    assert_eq!(usable_toggle_key(113), 113);
    assert_eq!(usable_toggle_key(122), 122);
    assert_eq!(usable_toggle_key(45), 45);
}

#[test]
fn toggle_key_f12_capture_and_ini_roundtrip() {
    let dir = std::env::temp_dir().join(format!("modmenu-f12-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ini_path = dir.join("ModMenu.ini");

    // Fresh default stays F2 (VK_F2 = 113).
    assert_eq!(toggle(&ini_path).unwrap(), 113);

    // Capturing F12 (VK_F12 = 123) in Settings updates Menu and writes cleanly to ModMenu.ini.
    assert!(is_valid_toggle_key(123));
    assert_eq!(key_ini_name(123), "F12");
    assert_eq!(parse_key("F12"), Some(123));

    let mut m = Menu::fake();
    m.capturing_key = true;
    assert!(m.apply_captured_key(123));
    assert!(!m.capturing_key);
    assert_eq!(m.toggle_key, 123);

    update(&ini_path, |s| patch(s, "ModMenu", "ToggleKey", &key_ini_name(m.toggle_key))).unwrap();
    assert_eq!(toggle(&ini_path).unwrap(), 123);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn player_ini_roundtrip() {
    use crate::tabs::player::{OPACITY, PROT_BULLETS, RUN_SPEED, SPECIAL_ABILITY};
    let dir = std::env::temp_dir().join(format!("modmenu-player-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // DIR is process-wide; set it once for save/load_settings.
    let _ = crate::DIR.set(dir.clone());
    // Only run the round trip in the one process whose DIR we own.
    if crate::DIR.get() != Some(&dir) {
        return;
    }
    let mut m = Menu::fake();
    m.tabs.player.values[PLAYER_INVINCIBLE] = Some(1.);
    m.tabs.player.dirty[PLAYER_INVINCIBLE] = Some(1.);
    m.tabs.player.values[PROT_BULLETS] = Some(1.);
    m.tabs.player.dirty[PROT_BULLETS] = Some(1.);
    m.tabs.player.values[RUN_SPEED] = Some(1.15);
    m.tabs.player.dirty[RUN_SPEED] = Some(1.15);
    m.tabs.player.values[OPACITY] = Some(50.);
    m.tabs.player.dirty[OPACITY] = Some(50.);
    m.tabs.player.values[SPECIAL_ABILITY] = Some(1.);
    m.tabs.player.dirty[SPECIAL_ABILITY] = Some(1.);
    // A one-shot action and an unavailable row are never saved.
    m.tabs.player.values[LAUNCH_UP] = Some(0.);
    m.tabs.player.values[FAST_SWIM] = Some(0.);
    assert!(m.save());
    assert_eq!(m.tabs.player.dirty, [None; ROW_COUNT]);
    let text = std::fs::read_to_string(dir.join("ModMenu.ini")).unwrap();
    assert!(text.contains("[Player]"), "{text}");
    assert!(text.contains("Invincible = 1"), "{text}");
    assert!(text.contains("Bullets = 1"), "{text}");
    assert!(text.contains("RunSpeed = 1.15"), "{text}");
    assert!(text.contains("Opacity = 50"), "{text}");
    assert!(text.contains("SpecialAbility = 1"), "{text}");
    assert!(!text.contains("LaunchUp"), "{text}");
    assert!(!text.contains("FastSwim"), "{text}");
    assert!(!text.contains("MaxHealth"), "{text}");
    assert!(!text.contains("FastRegeneration"), "{text}");
    // Old removed health keys in a saved INI are tolerated and ignored.
    let with_removed = text.replace(
        "[Player]\r\n",
        "[Player]\r\nMaxHealth = 500\r\nFastRegeneration = 1\r\n",
    );
    std::fs::write(dir.join("ModMenu.ini"), with_removed).unwrap();

    let mut loaded = Menu::fake();
    loaded.load_settings();
    assert_eq!(loaded.toggle_key, 113);
    assert_eq!(loaded.tabs.player.values[PLAYER_INVINCIBLE], Some(1.));
    assert_eq!(loaded.tabs.player.values[PROT_BULLETS], Some(1.));
    assert_eq!(loaded.tabs.player.values[RUN_SPEED], Some(1.15));
    // Old saved Opacity = 50 maps to the nearest real level (33 %).
    assert_eq!(loaded.tabs.player.values[OPACITY], Some(33.));
    assert_eq!(loaded.tabs.player.values[SPECIAL_ABILITY], Some(1.));
    assert_eq!(loaded.tabs.player.values.len(), ROW_COUNT);
    assert!(crate::player::invincible());
    assert_eq!(crate::player::protection_bits(), 1);
    assert_eq!(crate::player::run_speed(), 1150);
    assert_eq!(crate::player::opacity(), 33);
    assert!(crate::player::special_ability());

    // Reset shared atomics so other tests see clean defaults.
    crate::player::set_invincible(false);
    crate::player::set_protection(1, false);
    crate::player::set_run_speed(1000);
    crate::player::set_opacity(100);
    crate::player::set_special_ability(false);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sea_level_choice_table_and_restore_bookkeeping() {
    use crate::tabs::world::flood;
    assert_eq!(
        flood::CHOICES.iter().map(|&(_, meters)| meters).collect::<Vec<_>>(),
        vec![0.0, 2.0, 5.0, 10.0, 25.0, 50.0]
    );
    assert_eq!(flood::CHOICES[0].0, "Normal");
    assert_eq!(flood::DEFAULT_CHOICE, 0);
    assert!(flood::CHOICES.iter().all(|&(label, meters)| !label.is_empty() && meters.is_finite()));

    // The first write captures the exact original bits, including signed zero.
    let original = flood::SavedGlobals {
        offset_bits: (-0.0f32).to_bits(),
        vfx_bits: 1.25f32.to_bits(),
    };
    let mut book = flood::Bookkeeping::default();
    assert_eq!(book.capture(original), original);

    // Switching flood targets must not replace the pre-first-write baseline.
    let current_target = flood::SavedGlobals {
        offset_bits: 5.0f32.to_bits(),
        vfx_bits: 6.25f32.to_bits(),
    };
    assert_eq!(book.capture(current_target), original);
    let next = flood::target_bits(original, 25.0).unwrap();
    assert_eq!(f32::from_bits(next.offset_bits), 25.0);
    assert_eq!(f32::from_bits(next.vfx_bits), 26.25);

    // Restore returns the exact original bit patterns and clears the baseline.
    assert_eq!(book.restore(), Some(original));
    assert_eq!(book.restore(), None);
    assert_eq!(book.capture(current_target), current_target);

    assert!(flood::plausible(0.0));
    assert!(flood::plausible(-999.0));
    assert!(!flood::plausible(f32::NAN));
    assert!(!flood::plausible(f32::INFINITY));
    assert!(!flood::plausible(1001.0));
    assert!(flood::target_bits(original, 50.0).is_some());
    assert!(flood::target_bits(original, f32::NAN).is_none());
    assert!(flood::target_bits(original, 2000.0).is_none());
}

#[test]
fn clear_radius_table_and_population_allowlist() {
    use crate::tabs::world::clear;
    assert_eq!(
        clear::RADII,
        [("25 m", 25.0), ("50 m", 50.0), ("100 m", 100.0)]
    );
    assert_eq!(clear::RADII[clear::DEFAULT_RADIUS].1, 50.0);
    for ambient in 2..=5 {
        assert!(clear::is_ambient_population(ambient), "pop {ambient}");
    }
    for protected in [0, 1, 6, 7, 8, 9, 10, 15, 99] {
        assert!(!clear::is_ambient_population(protected), "pop {protected}");
    }
    assert!((clear::distance([0.0, 0.0, 0.0], [3.0, 4.0, 0.0]) - 5.0).abs() < 1e-5);
}

#[test]
fn clear_removals_respect_player_guard_mission_and_occupant_rules() {
    use crate::tabs::world::clear::{
        Descriptor, EntityId, Kind, Occupant, OccupantClass, select_removals,
    };
    let id = |n: u64| EntityId(n, 0);
    let ped_desc = |n: u64, x: f32, pop: u32, in_vehicle: Option<u64>| Descriptor {
        id: id(n),
        kind: Kind::Ped,
        pos: [x, 0.0, 0.0],
        pop_type: pop,
        is_player: false,
        is_guard: false,
        is_mission: false,
        protected_vehicle: false,
        in_vehicle: in_vehicle.map(id),
        occupants: Vec::new(),
    };
    let vehicle_desc = |n: u64, x: f32, pop: u32, occupants: Vec<Occupant>| Descriptor {
        id: id(n),
        kind: Kind::Vehicle,
        pos: [x, 0.0, 0.0],
        pop_type: pop,
        is_player: false,
        is_guard: false,
        is_mission: false,
        protected_vehicle: false,
        in_vehicle: None,
        occupants,
    };
    let ambient_occ = |n: u64| Occupant {
        id: id(n),
        class: OccupantClass::Ambient,
    };

    let mut player = ped_desc(2, 0.0, 0, None);
    player.is_player = true;
    let mut guard = ped_desc(3, 5.0, 5, None);
    guard.is_guard = true;
    let mut mission = ped_desc(4, 6.0, 7, None);
    mission.is_mission = true;
    let mut persistent = ped_desc(5, 7.0, 6, None);
    persistent.is_mission = false;
    let protected_ped = ped_desc(7, 4.0, 5, Some(20));
    let mut player_vehicle = vehicle_desc(20, 4.0, 2, Vec::new());
    player_vehicle.protected_vehicle = true;
    let guard_vehicle = vehicle_desc(
        21,
        5.0,
        5,
        vec![Occupant {
            id: id(3),
            class: OccupantClass::Guard,
        }],
    );
    let mission_vehicle = vehicle_desc(
        22,
        6.0,
        2,
        vec![Occupant {
            id: id(4),
            class: OccupantClass::Mission,
        }],
    );
    let unknown_occupied = vehicle_desc(
        25,
        10.0,
        2,
        vec![Occupant {
            id: id(9),
            class: OccupantClass::Unknown,
        }],
    );
    let empty_ambient_vehicle = vehicle_desc(23, 8.0, 2, Vec::new());
    let occupied_ambient_vehicle = vehicle_desc(24, 9.0, 5, vec![ambient_occ(8)]);
    let unknown_class_vehicle = vehicle_desc(
        26,
        11.0,
        2,
        vec![Occupant {
            id: id(10),
            class: OccupantClass::Unknown,
        }],
    );

    let descriptors = vec![
        ped_desc(1, 10.0, 5, None),
        player,
        guard,
        mission,
        persistent,
        ped_desc(6, 100.0, 5, None),
        protected_ped,
        player_vehicle,
        guard_vehicle,
        mission_vehicle,
        unknown_occupied,
        empty_ambient_vehicle,
        occupied_ambient_vehicle,
        unknown_class_vehicle,
        ped_desc(8, 9.0, 5, Some(24)),
        // Unreferenced ambient occupant id 9 is absent so vehicle 25 stays safe.
        // Ambient vehicle beyond radius:
        vehicle_desc(27, 51.0, 2, Vec::new()),
    ];
    let selection = select_removals([0.0, 0.0, 0.0], 50.0, &descriptors);
    let mut peds = selection.peds.clone();
    peds.sort_by_key(|e| e.0);
    assert_eq!(peds, vec![id(1), id(8)]);
    let mut vehicles = selection.vehicles.clone();
    vehicles.sort_by_key(|e| e.0);
    assert_eq!(vehicles, vec![id(23), id(24)]);
    assert_eq!(selection.skipped_guard, 1);
    assert_eq!(selection.skipped_mission, 2);

    use crate::tabs::world::clear::Filter;
    let mut traffic = selection.clone();
    traffic.restrict(Filter::Vehicles, &descriptors);
    assert_eq!(traffic.vehicles, vec![id(23), id(24)]);
    assert_eq!(traffic.peds, vec![id(8)]);
    let mut population = selection;
    population.restrict(Filter::Foot, &descriptors);
    assert!(population.vehicles.is_empty());
    assert_eq!(population.peds, vec![id(1)]);
}

#[test]
fn world_hub_has_only_links_and_moved_rows_live_on_their_new_pages() {
    use crate::core::tab::{Tab, Widget};
    use crate::tabs::world::TAB;
    let m = Menu::fake();
    let hub = (0..TAB.count(&m, 0))
        .map(|r| TAB.row_view(&m, 0, r))
        .collect::<Vec<_>>();
    assert_eq!(
        hub.iter().map(|v| v.label.as_str()).collect::<Vec<_>>(),
        [
            "Time",
            "Weather",
            "Bodyguards",
            "Traffic & Population",
            "Physics",
            "ESP",
            "Clean Up",
            "Filters",
            "Spawner",
        ]
    );
    for (r, view) in hub.iter().enumerate() {
        assert!(matches!(view.widget, Widget::Link), "{}", view.label);
        assert_eq!(TAB.current_row_id(&m, 0, r), None, "{}", view.label);
        assert!(!TAB.is_action(&m, TAB.index(&m, 0, r)));
        assert_eq!(
            TAB.fav_target(&m, 0, r),
            Some(Fav::Page(if r == 8 { crate::tabs::spawner::root() } else { crate::tabs::WORLD_BASE + [1, 2, 4, 5, 6, 7, 8, 11][r] }))
        );
    }
    let page = |name: &str| {
        TAB.pages()
            .iter()
            .position(|p| p.name == name)
            .unwrap_or_else(|| panic!("missing page {name}"))
    };
    for (name, expected) in [
        ("Physics", &["Gravity", "Game Speed", "Sea Level", "Reset World"][..]),
        ("Clean Up", &["Clear Area Radius", "Clear Nearby Area", "Reveal Map (saved in game)"][..]),
        (
            "Filters",
            &["Night Vision", "Thermal Vision", "Blackout", "Screen Filter"][..],
        ),
    ] {
        let p = page(name);
        let labels: Vec<String> = (0..TAB.count(&m, p))
            .map(|r| TAB.row_view(&m, p, r).label)
            .collect();
        assert_eq!(labels, expected, "{name}");
    }
    for token in [
        "row:World.SeaLevel",
        "row:World.ClearRadius",
        "row:World.ClearArea",
        "row:World.Reset",
        "row:World.NightVision",
        "row:World.ThermalVision",
        "row:World.Blackout",
        "row:World.ScreenFilter",
    ] {
        let target = Fav::decode(token).unwrap_or_else(|| panic!("token {token}"));
        let id = match target {
            Fav::Row(id) => id,
            other => panic!("expected row for {token}, got {other:?}"),
        };
        assert_eq!(target.encode().as_deref(), Some(token));
        assert!(TAB.row_label(id).is_some(), "label for {token}");
    }
    for (name, token) in [
        ("Physics", "page:Physics"),
        ("Clean Up", "page:Clean Up"),
        ("Time", "page:Time"),
        ("ESP", "page:ESP"),
        ("Filters", "page:Filters"),
    ] {
        let target = Fav::Page(crate::tabs::WORLD_BASE + page(name));
        assert_eq!(target.encode().as_deref(), Some(token));
        assert_eq!(Fav::decode(token), Some(target));
    }
}

#[test]
fn sea_level_log_line_has_required_fields_and_clear_filter_is_false_outside_radius() {
    use crate::tabs::world::clear::{Descriptor, EntityId, Kind, select_removals};
    use crate::tabs::world::flood;
    let before = flood::SavedGlobals {
        offset_bits: 0.0f32.to_bits(),
        vfx_bits: 0.0f32.to_bits(),
    };
    let after = flood::SavedGlobals {
        offset_bits: 5.0f32.to_bits(),
        vfx_bits: 5.0f32.to_bits(),
    };
    let line = flood::log_line("+5 m", before, after, "global:test");
    assert!(line.starts_with("world sea level: target=+5 m before=0.000 after=5.000 path=global:test"), "{line}");
    assert!(line.contains("vfx_before=0.000 vfx_after=5.000"), "{line}");

    let far = Descriptor {
        id: EntityId(99, 0),
        kind: Kind::Ped,
        pos: [50.01, 0.0, 0.0],
        pop_type: 5,
        is_player: false,
        is_guard: false,
        is_mission: false,
        protected_vehicle: false,
        in_vehicle: None,
        occupants: Vec::new(),
    };
    let selection = select_removals([0.0, 0.0, 0.0], 50.0, std::slice::from_ref(&far));
    assert!(selection.peds.is_empty());
    assert!(selection.vehicles.is_empty());
    assert_eq!(selection.skipped_mission, 0);
    assert_eq!(selection.skipped_guard, 0);
    let selection = select_removals([0.0, 0.0, 0.0], 100.0, &[far]);
    assert_eq!(selection.peds, vec![EntityId(99, 0)]);
}

#[test]
fn world_clear_reserves_whole_groups_and_checks_each_occupant_before_the_vehicle() {
    use crate::tabs::world::clear::{
        Descriptor, EntityId, Kind, Occupant, OccupantClass, apply_removals, select_removals,
    };
    let (car, driver, passenger, walker) =
        (EntityId(1, 0), EntityId(2, 0), EntityId(3, 0), EntityId(4, 0));
    let ped = |id, in_vehicle| Descriptor {
        id,
        kind: Kind::Ped,
        pos: [0.; 3],
        pop_type: 5,
        is_player: false,
        is_guard: false,
        is_mission: false,
        protected_vehicle: false,
        in_vehicle,
        occupants: vec![],
    };
    // Driver is reported by both sources, passenger only by the ped.
    let descriptors = [
        Descriptor {
            kind: Kind::Vehicle,
            occupants: vec![Occupant { id: driver, class: OccupantClass::Ambient }],
            ..ped(car, None)
        },
        ped(walker, None),
        ped(driver, Some(car)),
        ped(passenger, Some(car)),
    ];
    let selected = select_removals([0.; 3], 25., &descriptors);
    let simulate = |limit, failed| {
        let mut calls = vec![];
        let counts = apply_removals(&selected, &descriptors, limit, |id| {
            calls.push(id);
            Some(id) != failed
        });
        (calls, (counts.peds, counts.vehicles, counts.deleted))
    };
    assert_eq!(simulate(0, None), (vec![], (0, 0, 0)));
    assert_eq!(simulate(2, None), (vec![walker], (1, 0, 1)));
    let (calls, counts) = simulate(3, None);
    assert_eq!(counts, (2, 1, 3));
    assert!(calls[..2].contains(&driver) && calls[..2].contains(&passenger));
    assert_eq!(calls[2], car);
    let (calls, counts) = simulate(4, Some(passenger));
    assert_eq!(counts, (3, 1, 2));
    assert!(!calls.contains(&car));
    assert!(calls.contains(&driver) && calls.contains(&walker));
}

#[test]
fn world_clear_translates_native_population_before_filtering() {
    use crate::tabs::world::clear::{internal_population, is_ambient_population};
    for (index, native) in [1, 3, 4, 5, 6, 7, 8, 9].into_iter().enumerate() {
        assert_eq!(internal_population(native), index as u32 + 1);
    }
    for native in 0..=15 {
        assert_eq!(is_ambient_population(internal_population(native)), (3..=6).contains(&native));
    }
}

#[test]
fn world_clear_extended_radius_keeps_default_and_budget() {
    use crate::tabs::world::clear::{DEFAULT_RADIUS, RADIUS_CHOICES, Selection, EntityId, apply_removals};
    assert_eq!(RADIUS_CHOICES.map(|(_, m)| m), [25., 50., 100., 250., 500.]);
    assert_eq!(RADIUS_CHOICES[DEFAULT_RADIUS], ("50 m", 50.));
    let selection = Selection {
        vehicles: (1..=240).map(|i| EntityId(i, 0)).collect(),
        ..Selection::default()
    };
    let counts = apply_removals(&selection, &[], 200, |_| true);
    assert_eq!((counts.vehicles, counts.deleted), (200, 200));
}

#[test]
fn world_weather_rows_keep_labels_and_favorite_tokens() {
    use crate::core::tab::Tab;
    use crate::tabs::world::TAB;
    let m = Menu::fake();
    let page = |name: &str| {
        TAB.pages()
            .iter()
            .position(|p| p.name == name)
            .unwrap_or_else(|| panic!("{name} page"))
    };
    let labels = |p: usize| -> Vec<String> {
        (0..TAB.count(&m, p))
            .map(|r| TAB.row_view(&m, p, r).label)
            .collect()
    };
    assert_eq!(labels(page("Weather")), ["Sky", "Effects"]);
    assert_eq!(
        labels(page("Sky")),
        ["Category", "Weather Type", "Keep Weather", "Back to Normal Weather"]
    );
    assert_eq!(
        labels(page("Effects")),
        ["Rain", "Wind", "Lightning Strike"]
    );
    for token in [
        "row:World.Sky",
        "row:World.Persist",
        "row:World.Rain",
        "row:World.Wind",
        "row:World.Lightning",
        "row:World.WeatherReset",
    ] {
        let target = Fav::decode(token).unwrap_or_else(|| panic!("token {token}"));
        let id = match target {
            Fav::Row(id) => id,
            other => panic!("expected row for {token}, got {other:?}"),
        };
        assert_eq!(target.encode().as_deref(), Some(token));
        assert!(TAB.row_label(id).is_some(), "label for {token}");
    }
    // Release Weather's old token maps safely to the Keep Weather switch.
    assert_eq!(
        Fav::decode("row:World.Clear"),
        Fav::decode("row:World.Persist")
    );
    assert_eq!(
        Fav::decode("row:World.Clear").unwrap().encode().as_deref(),
        Some("row:World.Persist")
    );
    // Removed Snow/Snow Day rows drop old favorites/keybinds safely.
    assert_eq!(Fav::decode("row:World.Snow"), None);
    assert_eq!(Fav::decode("row:World.SnowDay"), None);
}

#[test]
fn player_new_clothing_categories_have_public_look_rows_and_generated_data() {
    use crate::core::tab::Tab;
    use crate::player::{clothing_choice_text, clothing_item, clothing_items, clothing_len,
        next_clothing_index, ClothingType as T, OutfitSnapshot, CHAR_HASH_JASON, CHAR_HASH_LUCIA};
    use crate::tabs::player::{HATS_ROW, GLASSES_ROW, GLOVES_ROW, BAGS_ROW, JEWELLERY_ROW,
        MASKS_ROW, SOCKS_ROW, HAIR_ROW, DRESSES_ROW, COVERALLS_ROW, SWIMSUITS_ROW, VESTS_ROW,
        BODY_ARMOR_ROW, HEADPHONES_ROW, ROWS, ROW_COUNT, TAB};
    let mut m = Menu::fake();
    m.page = OUTFITS_PAGE;
    let mut snap = OutfitSnapshot::default();
    snap.char_hash = CHAR_HASH_LUCIA;
    snap.valid = true;
    snap.count = 2;
    snap.ids[0] = 0x1111_2222;
    snap.ids[1] = 0x3333_4444;
    for (row, key, label, kind) in [
        (HATS_ROW, "HatsClothing", "Hats", T::Hats),
        (GLASSES_ROW, "GlassesClothing", "Glasses", T::Glasses),
        (GLOVES_ROW, "GlovesClothing", "Gloves", T::Gloves),
        (BAGS_ROW, "BagsClothing", "Bags", T::Bags),
        (JEWELLERY_ROW, "JewelleryClothing", "Jewellery", T::Jewellery),
        (MASKS_ROW, "MasksClothing", "Masks", T::Masks),
        (SOCKS_ROW, "SocksClothing", "Socks", T::Socks),
        (HAIR_ROW, "HairClothing", "Hair", T::Hair),
        (DRESSES_ROW, "DressesClothing", "Dresses", T::Dresses),
        (COVERALLS_ROW, "CoverallsClothing", "Coveralls", T::Coveralls),
        (SWIMSUITS_ROW, "SwimsuitsClothing", "Swimsuits", T::Swimsuits),
        (VESTS_ROW, "VestsClothing", "Vests & Gilets", T::Vests),
        (BODY_ARMOR_ROW, "BodyArmorClothing", "Body Armor", T::BodyArmor),
        (HEADPHONES_ROW, "HeadphonesClothing", "Headphones", T::Headphones),
    ] {
        assert_eq!(ROWS[row], (key, label));
        assert_eq!(TAB.row_label(row), Some(label));
        let n = clothing_len(&snap, kind);
        assert!(n > 0 && n <= 2048, "{label}: {n}");
        let entry = clothing_items(CHAR_HASH_LUCIA, kind)[0];
        assert_eq!(clothing_item(&snap, kind, 0), Some(entry.id));
        assert_eq!(clothing_choice_text(&snap, kind, 0), crate::tabs::player::clothing_names::name(entry.id).unwrap_or(entry.name));
        let next = next_clothing_index(&snap, kind, n - 1, n, true);
        assert_eq!(next, 0);
        let prev = next_clothing_index(&snap, kind, 0, n, false);
        assert_eq!(prev, n - 1);
        let token = crate::tabs::encode_row_token(row).unwrap();
        assert_eq!(crate::tabs::decode_row_token("Player", token.strip_prefix("row:Player.").unwrap()), Some(row));
        // The generated catalog for both characters is populated (except male swimsuits).
        if kind == T::Swimsuits {
            assert!(clothing_items(CHAR_HASH_JASON, kind).is_empty());
        } else {
            assert!(!clothing_items(CHAR_HASH_JASON, kind).is_empty(), "{label}");
        }
    }
    assert!(ROW_COUNT > HAIR_ROW);
    // Selecting a row through the menu advances the same category index the UI uses.
    let row_idx = (0..m.count()).find(|&r| m.index(r) == HATS_ROW).unwrap();
    m.row = row_idx;
    assert_eq!(m.index(row_idx), HATS_ROW);
    assert!(clothing_choice_text(&snap, T::Outfits, 0) == "Outfit 01");
    // Outfit rows still use the live snapshot list and never show a generated name.
    assert_eq!(clothing_choice_text(&snap, T::Outfits, 1), "Outfit 02");
}

#[test]
fn player_generated_clothing_names_are_specific_and_unique() {
    use crate::player::{clothing_items, ClothingType as T, CHAR_HASH_JASON, CHAR_HASH_LUCIA};
    use std::collections::{HashMap, HashSet};
    for (who, char_hash) in [("Lucia", CHAR_HASH_LUCIA), ("Jason", CHAR_HASH_JASON)] {
        let mut id_for_name: HashMap<&str, u32> = HashMap::new();
        let mut names_by_category: HashMap<u32, HashMap<&str, u32>> = HashMap::new();
        for kind in T::ALL {
            if kind == T::Outfits {
                continue;
            }
            let mut row_names = HashSet::new();
            for item in clothing_items(char_hash, kind) {
                assert!(!item.name.is_empty(), "{who} {} {:08X}: empty name", kind.label(), item.id);
                assert!(
                    item.name.chars().any(|c| c.is_ascii_alphabetic()),
                    "{who} {} {:08X}: name is not readable: {:?}",
                    kind.label(), item.id, item.name
                );
                assert!(
                    !item.name.contains("0x")
                        && !item.name.chars().all(|c| c.is_ascii_hexdigit() || c == 'x' || c == 'X'),
                    "{who} {} {:08X}: bare hash name: {:?}",
                    kind.label(), item.id, item.name
                );
                assert!(
                    row_names.insert(item.name),
                    "{who} {}: duplicate name {:?}", kind.label(), item.name
                );
                if let Some(previous) = id_for_name.insert(item.name, item.id) {
                    assert_eq!(
                        previous, item.id,
                        "{who}: name {:?} is shared by {:08X} and {:08X}",
                        item.name, previous, item.id
                    );
                }
                let category_names = names_by_category.entry(item.category).or_default();
                if let Some(previous) = category_names.insert(item.name, item.id) {
                    assert_eq!(
                        previous, item.id,
                        "{who} category {:08X}: duplicate name {:?} for {:08X} and {:08X}",
                        item.category, item.name, previous, item.id
                    );
                }
            }
        }
    }
    // Specific sub-catalogs from catalog_shop_sp / kit sub-categories, pinned by item id.
    let pinned = [
        (CHAR_HASH_LUCIA, T::Tops, 0x038A_C7D7, "Tank Top 01"),
        (CHAR_HASH_LUCIA, T::Tops, 0x18CD_978D, "Crop Top 01"),
        (CHAR_HASH_LUCIA, T::Glasses, 0x0E8A_9C30, "Sunglasses 01"),
        (CHAR_HASH_LUCIA, T::Jewellery, 0x1D51_92CC, "Earrings 01"),
        (CHAR_HASH_LUCIA, T::Hats, 0x285D_9472, "Souvenir Baseball Cap 01"),
        (CHAR_HASH_JASON, T::Bottoms, 0x183F_FC97, "Jeans 01"),
        (CHAR_HASH_JASON, T::Glasses, 0x14D0_6DCA, "Vintage Eyewear 01"),
    ];
    for (char_hash, kind, id, expected) in pinned {
        let item = clothing_items(char_hash, kind)
            .iter()
            .find(|item| item.id == id)
            .unwrap_or_else(|| panic!("missing pinned item {:08X} in {}", id, kind.label()));
        assert_eq!(item.name, expected, "pinned name for {:08X}", id);
    }
}

#[test]
fn sound_loading_and_paused_fiber_transitions() {
    use crate::sound::{observed_state, state_name};
    for (latch, loading, seen, active, expected) in [
        (false, false, false, false, "loading"),
        (false, true, true, true, "loading"),
        (false, true, true, false, "loading"),
        (false, false, true, false, "paused"),
        (true, false, true, true, "paused"),
        (false, false, true, true, "ingame"),
    ] {
        assert_eq!(state_name(observed_state(latch, loading, seen, active)), expected);
    }
}

#[test]
fn loading_cues_use_the_preloaded_frontend_set() {
    use crate::sound::*;
    for pair in [CUE_OPEN, CUE_CLOSE].into_iter().flatten() {
        assert_eq!(loading_pair(pair), pair);
    }
    let frontend = 0xc39b8368;
    for pair in [CUE_NAVIGATE, CUE_CHANGE, CUE_SLIDER, CUE_BACK, CUE_SELECT, CUE_CONFIRM, CUE_ERROR]
        .into_iter()
        .flatten()
    {
        let mapped = loading_pair(pair);
        assert_eq!(mapped.1, frontend, "pair {pair:08x?} maps into FRONTEND_MENU_SOUNDS");
    }
    // Tab prev/next/toggle have no FRONTEND_MENU_SOUNDS key; fall back to Select.
    for pair in [CUE_TAB_PREV, CUE_TAB_NEXT, CUE_TOGGLE].into_iter().flatten() {
        let mapped = loading_pair(pair);
        assert_eq!(Some(mapped), Some((0xb18082d7, frontend)));
    }
}

#[test]
fn loading_creation_alone_does_not_confirm_start() {
    use crate::sound::start_reason;
    assert_eq!(start_reason(None), "handle_missing");
    assert_eq!(start_reason(Some(0)), "start_pending");
    assert_eq!(start_reason(Some(1)), "start_accepted");
    for status in [2, 0x15, u32::MAX] {
        assert_eq!(start_reason(Some(status)), "start_rejected");
    }
}

#[test]
fn weapon_attachment_labels_are_descriptive_and_unique() {
    use crate::weapons::data::{COMPONENTS, GROUPS, WEAPONS};
    for c in COMPONENTS {
        assert!(!c.name.trim().is_empty());
        if let Some((kind, suffix)) = c.name.rsplit_once(' ') {
            let placeholder = GROUPS.contains(&kind) || kind == "Option" || kind == "Foregrip";
            assert!(!(placeholder && suffix.parse::<usize>().is_ok()), "{}", c.name);
        }
    }
    for w in WEAPONS {
        let mut names = std::collections::HashSet::new();
        for &idx in w.attachments {
            let name = COMPONENTS[idx].name;
            assert!(names.insert(name.to_ascii_lowercase()), "{} / {}", w.name, name);
        }
    }
}

#[test]
fn loading_pcm_uses_loading_flag_even_before_pause_latch_clears() {
    use crate::sound::loading_pcm::enabled;
    for flag in [0, 1, 2, 3, 0xff] {
        assert!(!enabled(0, flag));
        for loading in [1, 2, 3] {
            assert_eq!(enabled(loading, flag), flag & 1 != 0);
        }
    }
}

#[test]
fn loading_pcm_cues_are_distinct_bounded_mono_waves() {
    use crate::sound::{Cue::*, loading_pcm::wave};
    let waves = [Open, Close, Navigate, Change, Slider, TabPrev, TabNext, Select, Confirm, Back, Toggle, Error].map(wave);
    for (i, wav) in waves.iter().enumerate() {
        assert!(!waves[..i].contains(wav));
        let word = |n: usize| u32::from_le_bytes(wav[n..n + 4].try_into().unwrap());
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(&wav[8..16], b"WAVEfmt ");
        assert_eq!(word(4) as usize + 8, wav.len());
        assert_eq!(word(20), 0x00010001);
        assert_eq!(word(24), 24000);
        assert_eq!(word(28), 48000);
        assert_eq!(word(32), 0x00100002);
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(word(40) as usize + 44, wav.len());
        let peak = wav[44..].chunks_exact(2)
            .map(|pair| i16::from_le_bytes([pair[0], pair[1]]).unsigned_abs()).max().unwrap();
        assert!((5000..=6800).contains(&peak));
        assert_eq!(&wav[44..46], &[0, 0]);
        assert_eq!(&wav[wav.len() - 2..], &[0, 0]);
    }
}

#[test]
fn loading_pcm_asset_mapping_and_missing_pack() {
    use crate::sound::{Cue::*, loading_pcm::{asset, recording}};
    assert_eq!(asset(Change), asset(Slider));
    assert_eq!(asset(TabPrev), asset(TabNext));
    let mut pack = b"MENU24K1".to_vec();
    let rows = [
        (Open, 0x14c4e9bdu32, 38912u32),
        (Close, 0x0e69d3cc, 41984),
        (Navigate, 0x306289d4, 4420),
        (Change, 0x83875608, 4420),
        (TabPrev, 0x603c2b0e, 4420),
        (Select, 0xbea25ea1, 19456),
        (Confirm, 0x857c4a54, 22528),
        (Back, 0xc4557289, 10288),
        (Toggle, 0xadbd3722, 21034),
        (Error, 0xac3aa67c, 69120),
    ];
    for (cue, hash, size) in rows {
        assert_eq!(asset(cue), hash);
        pack.extend(hash.to_le_bytes());
        pack.extend(size.to_le_bytes());
        pack.resize(pack.len() + size as usize, hash as u8);
    }
    for (cue, hash, size) in rows {
        let bytes = recording(&pack, cue).unwrap();
        assert_eq!(bytes.len(), size as usize);
        assert!(bytes.iter().all(|b| *b == hash as u8));
    }
    assert_eq!(recording(&pack, Slider), recording(&pack, Change));
    assert_eq!(recording(&pack, TabNext), recording(&pack, TabPrev));
    assert_eq!(recording(&pack, Error), recording(&pack, Error));
    assert!(recording(&[], Select).is_none());
    assert!(recording(&pack[..pack.len() - 1], Open).is_none());
    pack[8] ^= 1;
    assert!(recording(&pack, Select).is_none());
}

#[test]
fn loading_pcm_local_pack_when_present() {
    use crate::sound::{Cue::*, loading_pcm::recording};
    let path = std::path::Path::new("research/menu-audio/local/loading.pcm");
    if path.exists() {
        let pack = std::fs::read(path).unwrap();
        for cue in [Open, Close, Navigate, Change, Slider, TabPrev, TabNext, Select, Confirm, Back, Toggle, Error] {
            let bytes = recording(&pack, cue).unwrap();
            assert!(bytes.iter().any(|b| *b != 0), "{cue:?}");
        }
    }
}

#[test]
fn outfit_slots_group_every_bottom_and_dress() {
    use crate::player::{kit_is_hat, kit_slot_names, kits_conflict};
    use crate::tabs::player::clothing_data as cd;
    let bottoms = cd::LUCIA_BOTTOMS;
    for a in bottoms {
        assert_eq!(cd::kit_slots(a.id) & cd::SLOT_BOTTOM, cd::SLOT_BOTTOM, "{}", a.name);
        for b in bottoms {
            assert!(a.id == b.id || kits_conflict(a.id, b.id), "{} vs {}", a.name, b.name);
        }
    }
    let top = cd::LUCIA_TOPS.iter().find(|i| i.sub == "Hoodies").unwrap();
    let jeans = bottoms.iter().find(|i| i.sub == "Jeans").unwrap();
    let shorts = bottoms.iter().find(|i| i.sub == "Denim Shorts").unwrap();
    assert_ne!(jeans.category, shorts.category);
    assert!(kits_conflict(jeans.id, shorts.id));
    assert!(!kits_conflict(top.id, jeans.id));
    for t in cd::LUCIA_TOPS {
        assert_eq!(cd::kit_slots(t.id) & cd::SLOT_TOP, cd::SLOT_TOP, "{}", t.name);
        assert!(t.id == top.id || kits_conflict(top.id, t.id), "{}", t.name);
    }
    // Dresses (Mini Dresses / One Pieces categories) occupy top AND bottom.
    let dress = 0xA1E59519;
    assert_eq!(cd::kit_slots(dress), cd::SLOT_TOP | cd::SLOT_BOTTOM);
    assert!(kits_conflict(top.id, dress));
    assert!(kits_conflict(jeans.id, dress));
    assert_eq!(kit_slot_names(cd::kit_slots(dress)), "top+bottom");
    for h in cd::LUCIA_HATS {
        assert!(kit_is_hat(h.id), "{}", h.name);
    }
}

#[test]
fn outfit_slots_group_shoes_and_hats_but_keep_jewellery_stackable() {
    use crate::player::kits_conflict;
    use crate::tabs::player::clothing_data as cd;
    let boot = cd::LUCIA_SHOES.iter().find(|i| i.sub == "Boots").unwrap();
    let sneaker = cd::LUCIA_SHOES.iter().find(|i| i.sub == "Sneakers").unwrap();
    assert_ne!(boot.category, sneaker.category);
    assert!(kits_conflict(boot.id, sneaker.id));
    let cap = cd::LUCIA_HATS.iter().find(|i| i.sub == "Baseball Caps").unwrap();
    let helmet = cd::LUCIA_HATS.iter().find(|i| i.sub == "Helmets").unwrap();
    assert_ne!(cap.category, helmet.category);
    assert!(kits_conflict(cap.id, helmet.id));
    let watch = cd::LUCIA_JEWELLERY.iter().find(|i| i.sub == "Watches").unwrap();
    let necklace = cd::LUCIA_JEWELLERY.iter().find(|i| i.sub == "Necklaces").unwrap();
    assert!(!kits_conflict(watch.id, necklace.id));
}

#[test]
fn remember_options_settings_row_saves_and_resets() {
    use crate::core::tab::{Tab, Widget};
    let dir = std::env::temp_dir().join(format!("modmenu-remember-row-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ini = dir.join("ModMenu.ini");

    // Missing file/key defaults to ON.
    assert!(crate::ini::remember_options(&ini));
    std::fs::write(&ini, "[ModMenu]\r\nLanguage = de\r\n").unwrap();
    assert!(crate::ini::remember_options(&ini));

    let mut m = Menu::fake();
    m.page = SETTINGS_PAGE;
    m.row = crate::tabs::settings::REMEMBER_ROW;
    assert_eq!(m.row_view(m.row).label, "Remember Options");
    assert!(matches!(m.row_view(m.row).widget, Widget::Switch { on: true }));
    m.press(crate::keys::LEFT);
    assert!(!m.remember_options);
    assert!(m.tabs.settings.dirty);
    assert!(matches!(m.row_view(m.row).widget, Widget::Switch { on: false }));

    let mut saved = String::new();
    Tab::save(&crate::tabs::settings::TAB, &m, &mut saved);
    assert!(saved.contains("RememberOptions = false"), "{saved}");
    std::fs::write(&ini, &saved).unwrap();
    assert!(!crate::ini::remember_options(&ini));

    let mut loaded = Menu::fake();
    Tab::load(&crate::tabs::settings::TAB, &mut loaded, &ini);
    assert!(!loaded.remember_options);
    loaded.page = SETTINGS_PAGE;
    loaded.row = crate::tabs::settings::REMEMBER_ROW;
    loaded.press(crate::keys::RIGHT);
    assert!(loaded.remember_options);
    let mut saved_on = String::new();
    Tab::save(&crate::tabs::settings::TAB, &loaded, &mut saved_on);
    assert!(saved_on.contains("RememberOptions = true"), "{saved_on}");
    std::fs::write(&ini, &saved_on).unwrap();
    assert!(crate::ini::remember_options(&ini));

    // Reset to defaults sets it back to ON and rewrites the ini with only the reset header.
    loaded.remember_options = false;
    assert!(crate::tabs::settings::reset_everything(&mut loaded, Some(&ini)));
    assert!(loaded.remember_options);
    let reset_text = std::fs::read_to_string(&ini).unwrap();
    assert!(reset_text.contains("reset to defaults"), "{reset_text}");
    assert!(!reset_text.contains("RememberOptions") && !reset_text.contains("MenuScale"), "{reset_text}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn remember_options_off_skips_feature_values_but_keeps_menu_settings() {
    use crate::i18n::{ButtonIcons, Language};
    use crate::menu::{Fav, MenuScale};
    use crate::pad::PadCombo;
    use crate::tabs::player::PLAYER_INVINCIBLE;
    use crate::tabs::settings::SETTINGS_PAGE;

    let dir = std::env::temp_dir().join(format!("modmenu-remember-off-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("presets")).unwrap();
    std::fs::write(
        dir.join("presets").join("preset-1.ini"),
        "; preset\r\n[Preset]\r\nName = Test 1\r\n[Weapons]\r\nEndlessAmmo = true\r\n",
    )
    .unwrap();
    let ini = dir.join("ModMenu.ini");
    let text = "\
[ModMenu]\r\n\
RememberOptions = false\r\n\
MenuScale = Large\r\n\
Language = de\r\n\
ButtonIcons = PlayStation\r\n\
ToggleKey = F3\r\n\
ControllerOpen = LB+RB\r\n\
Favorites = page:Settings,row:Player.Invincible\r\n\
[Keybinds]\r\n\
row:Player.Invincible = key:G\r\n\
[Teleport]\r\n\
Locations = 2|1,1,2,3|2,2,3,4\r\n\
[StoryOutfit]\r\n\
Jason = 0x1234ABCD\r\n\
[Player]\r\n\
Invincible = 1\r\n\
MaxHealth = 500\r\n\
RunSpeed = 1.15\r\n\
NoClip = 1\r\n\
FreezeYourself = 1\r\n\
[Weapons]\r\n\
EndlessAmmo = true\r\n\
Finish = 3\r\n\
[Vehicles]\r\n\
SpawnInside = 0\r\n\
KeepClean = 1\r\n\
NoVehicleDamage = 1\r\n\
[World]\r\n\
Traffic = 0\r\n\
People = 0\r\n\
EspEnabled = 1\r\n\
[Animations]\r\n\
Loop = 0\r\n\
UpperBody = 1\r\n\
StopWhenMoving = 0\r\n\
[FirstPerson]\r\n\
Enabled = true\r\n\
InVehicles = true\r\n\
[Freecam]\r\n\
BaseSpeed = 12.5\r\n\
[NoClip]\r\n\
BaseSpeed = 30\r\n\
[LongGunCarry]\r\n\
Enabled = 1\r\n\
[ClothingHider]\r\n\
Enabled = 1\r\n\
HideHat = 1\r\n";
    std::fs::write(&ini, text).unwrap();

    let defaults = Menu::fake();
    let mut m = Menu::fake();
    let (restored, skipped) = m.load_settings_from(&ini);
    assert_eq!((restored, skipped), (0, 23));
    assert!(!m.remember_options);

    // Menu settings, favorites, keybinds, presets and saved teleport locations stay kept.
    assert_eq!(m.menu_scale, MenuScale::Large);
    assert_eq!(m.language, Language::De);
    assert_eq!(m.button_icons, ButtonIcons::PlayStation);
    assert_eq!(m.toggle_key, crate::keys::parse_key("F3").unwrap());
    assert_eq!(m.pad_combo, PadCombo::LbRb);
    assert_eq!(
        m.favorites,
        vec![Fav::Page(SETTINGS_PAGE), Fav::Row(PLAYER_INVINCIBLE)]
    );
    assert_eq!(m.binds.rows.len(), 1);
    assert_eq!(m.tabs.settings.presets.len(), 1);
    assert_ne!(m.tabs.teleport, crate::tabs::teleport::State::default());

    // Every persisted feature tab stays at its default.
    assert_eq!(m.tabs.player.values, defaults.tabs.player.values);
    assert_eq!(m.tabs.weapons.values, defaults.tabs.weapons.values);
    assert_eq!(m.tabs.vehicles.values, defaults.tabs.vehicles.values);
    assert!(m.tabs.world == defaults.tabs.world);
    assert_eq!(m.tabs.animations, defaults.tabs.animations);
    // Loading never rewrites the saved feature values while OFF.
    assert_eq!(std::fs::read_to_string(&ini).unwrap(), text);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn remember_options_on_restores_feature_values() {
    use crate::tabs::vehicles::{
        OPT_AUTO_REPAIR, OPT_KEEP_CLEAN, OPT_KEEP_ENGINE, OPT_NO_DAMAGE, OPT_NO_GRAVITY,
    };
    use crate::tabs::weapons::{
        OPT_ENDLESS_AMMO, OPT_FINISH, OPT_NO_RELOAD, OPT_WARP_SHOT,
    };

    let dir = std::env::temp_dir().join(format!("modmenu-remember-on-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ini = dir.join("ModMenu.ini");
    let text = "\
[ModMenu]\r\n\
RememberOptions = true\r\n\
Language = de\r\n\
[Weapons]\r\n\
EndlessAmmo = true\r\n\
NoReload = true\r\n\
WarpShot = true\r\n\
Finish = 3\r\n\
[Vehicles]\r\n\
SpawnInside = 0\r\n\
NoVehicleDamage = 1\r\n\
AutoRepair = 1\r\n\
KeepClean = 1\r\n\
KeepEngineRunning = 1\r\n\
NoVehicleGravity = 1\r\n\
[World]\r\n\
Traffic = 0\r\n\
People = 0\r\n\
EspEnabled = 1\r\n\
EspShow = 1\r\n\
EspRange = 0\r\n\
EspHealthBar = 0\r\n\
EspLabels = 1\r\n\
EspColour = 1\r\n\
[Animations]\r\n\
Loop = 0\r\n\
UpperBody = 1\r\n\
StopWhenMoving = 0\r\n";
    std::fs::write(&ini, text).unwrap();

    let defaults = Menu::fake();
    let mut m = Menu::fake();
    let (restored, skipped) = m.load_settings_from(&ini);
    assert_eq!((restored, skipped), (21, 0));
    assert!(m.remember_options);
    assert_eq!(m.language, crate::i18n::Language::De);

    assert_eq!(m.tabs.weapons.values[OPT_ENDLESS_AMMO], 1.0);
    assert_eq!(m.tabs.weapons.values[OPT_NO_RELOAD], 1.0);
    assert_eq!(m.tabs.weapons.values[OPT_WARP_SHOT], 1.0);
    assert_eq!(m.tabs.weapons.values[OPT_FINISH], 3.0);
    for opt in [OPT_NO_DAMAGE, OPT_AUTO_REPAIR, OPT_KEEP_CLEAN, OPT_KEEP_ENGINE, OPT_NO_GRAVITY] {
        assert_eq!(m.tabs.vehicles.values[opt], 1.0, "vehicle option {opt}");
    }
    assert!(m.tabs.world != defaults.tabs.world);
    assert!(!m.tabs.animations.loop_anim);
    assert!(m.tabs.animations.upper_body);
    assert!(!m.tabs.animations.stop_when_moving);
    assert_eq!(std::fs::read_to_string(&ini).unwrap(), text);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn service_config_startup_respects_remember_options() {
    use crate::freecam::config as fc;
    use crate::ini::SectionSource;

    let dir = std::env::temp_dir().join(format!("modmenu-remember-service-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ini = dir.join("ModMenu.ini");
    let old_freecam = dir.join("Freecam.ini");
    let old_longgun = dir.join("LongGunCarry.ini");
    std::fs::write(&old_freecam, "[Freecam]\r\nFov = 88\r\n").unwrap();
    std::fs::write(&old_longgun, "[LongGunCarry]\r\nEnabled = 1\r\n").unwrap();
    let text = "[ModMenu]\r\nRememberOptions = false\r\n[Freecam]\r\nFov = 99\r\nBaseSpeed = 42\r\n";
    std::fs::write(&ini, text).unwrap();

    // Startup service loaders ignore saved sections while OFF and use built-in defaults.
    let (body, source) = crate::ini::ensure_feature_section(
        &ini,
        "Freecam",
        Some(&old_freecam),
        fc::DEFAULT_INI_CONTENT,
        &["ToggleKey"],
    )
    .unwrap();
    assert_eq!(source, SectionSource::RememberOff);
    let (cfg, warnings) = fc::parse_ini(&body);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(cfg, fc::Config::default());
    assert_eq!(std::fs::read_to_string(&ini).unwrap(), text);

    let (body, source) = crate::ini::ensure_feature_section(
        &ini,
        "LongGunCarry",
        Some(&old_longgun),
        crate::longgun::config::DEFAULT_INI_CONTENT,
        &["ToggleKey"],
    )
    .unwrap();
    assert_eq!(source, SectionSource::RememberOff);
    let (cfg, warnings) = crate::longgun::config::parse_ini(&body);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(!cfg.enabled);
    assert_eq!(std::fs::read_to_string(&ini).unwrap(), text);

    // The ungated read used by explicit preset loads still sees the saved values.
    let (body, source) = crate::ini::ensure_section(
        &ini,
        "Freecam",
        Some(&old_freecam),
        fc::DEFAULT_INI_CONTENT,
        &["ToggleKey"],
    )
    .unwrap();
    assert_eq!(source, SectionSource::Existing);
    let (cfg, _) = fc::parse_ini(&body);
    assert_eq!(cfg.fov_deg, Some(99.0));
    assert!((cfg.base_speed - 42.0).abs() < 1e-9);

    // With Remember Options ON the startup loader restores the saved section.
    std::fs::write(
        &ini,
        "[ModMenu]\r\nRememberOptions = true\r\n[Freecam]\r\nFov = 99\r\nBaseSpeed = 42\r\n",
    )
    .unwrap();
    let (body, source) = crate::ini::ensure_feature_section(
        &ini,
        "Freecam",
        Some(&old_freecam),
        fc::DEFAULT_INI_CONTENT,
        &["ToggleKey"],
    )
    .unwrap();
    assert_eq!(source, SectionSource::Existing);
    let (cfg, _) = fc::parse_ini(&body);
    assert_eq!(cfg.fov_deg, Some(99.0));
    assert!((cfg.base_speed - 42.0).abs() < 1e-9);
    let _ = std::fs::remove_dir_all(&dir);
}
