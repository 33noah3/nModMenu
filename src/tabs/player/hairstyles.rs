use super::*;
use std::sync::OnceLock;

struct Group {
    name: &'static str,
    page: usize,
    indices: Vec<usize>,
}

fn style_key(name: &str) -> String {
    let suffix = name.rsplit(" - ").next().unwrap();
    let cut = suffix
        .rsplit(" Hair")
        .next()
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap();
    match cut.to_ascii_lowercase().as_str() {
        "wigsbob" => "bob".into(),
        "wigslob" => "lob".into(),
        "cap" => "buzzcut".into(),
        "crew" => "crewcut".into(),
        "fingerwave" => "fingerwaves".into(),
        "boxbraid" => "boxbraids".into(),
        key => key.into(),
    }
}

fn groups(character: u32) -> &'static [Group] {
    static JASON: OnceLock<Vec<Group>> = OnceLock::new();
    static LUCIA: OnceLock<Vec<Group>> = OnceLock::new();
    let cache = match character {
        engine::CHAR_HASH_JASON => &JASON,
        engine::CHAR_HASH_LUCIA => &LUCIA,
        _ => return &[],
    };
    cache.get_or_init(|| {
        let styles = hair::styles(character);
        let mut cuts = std::collections::BTreeMap::<String, Vec<usize>>::new();
        for (i, s) in styles.iter().enumerate() {
            cuts.entry(style_key(s.name)).or_default().push(i);
        }
        let sort_entries = |ids: &mut Vec<usize>| {
            ids.sort_by(|&a, &b| {
                styles[a]
                    .name
                    .to_ascii_lowercase()
                    .cmp(&styles[b].name.to_ascii_lowercase())
                    .then_with(|| styles[a].name.cmp(styles[b].name))
            });
        };
        let mut result = Vec::new();
        for (i, &(kind, name, _, _)) in clothing_data::PAGES.iter().enumerate() {
            if kind != engine::ClothingType::Hair.index() || name.is_empty() {
                continue;
            }
            let mut indices = if name == "Other" {
                cuts.values().flatten().copied().collect::<Vec<_>>()
            } else {
                let key = name.to_ascii_lowercase().replace(' ', "");
                if cuts.get(&key).is_none_or(|v| v.len() < 3) {
                    continue;
                }
                cuts.remove(&key).unwrap()
            };
            if !indices.is_empty() {
                sort_entries(&mut indices);
                result.push(Group {
                    name,
                    page: FIRST_CLOTHING + i,
                    indices,
                });
            }
        }
        result.sort_by(|a, b| {
            (a.name == "Other")
                .cmp(&(b.name == "Other"))
                .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
        });
        result
    })
}

pub(super) struct List {
    character: u32,
    groups: &'static [Group],
    sub: Option<usize>,
}

pub(super) fn list(m: &Menu, page: usize) -> Option<List> {
    let &(kind, name, _, _) = clothing_data::PAGES.get(page.checked_sub(FIRST_CLOTHING)?)?;
    if kind != engine::ClothingType::Hair.index() {
        return None;
    }
    let character = if !m.live && m.tabs.player.outfit_char == 0 {
        engine::CHAR_HASH_LUCIA
    } else {
        m.tabs.player.outfit_char
    };
    let groups = groups(character);
    Some(List {
        character,
        groups,
        sub: (!name.is_empty()).then(|| {
            groups
                .iter()
                .position(|g| g.page == page)
                .unwrap_or(usize::MAX)
        }),
    })
}

impl List {
    fn index(&self, row: usize) -> Option<usize> {
        self.groups.get(self.sub?)?.indices.get(row).copied()
    }
    pub(super) fn len(&self) -> usize {
        self.sub.map_or(self.groups.len() + 1, |i| {
            self.groups.get(i).map_or(0, |g| g.indices.len())
        })
    }
    pub(super) fn target(&self, row: usize) -> Option<usize> {
        if self.sub.is_some() {
            return None;
        }
        Some(crate::tabs::PLAYER_BASE + self.groups.get(row.checked_sub(1)?)?.page)
    }
    pub(super) fn view(&self, m: &Menu, row: usize) -> RowView {
        if self.sub.is_none() && row == 0 {
            return RowView::new(
                "Restore Original Hair",
                Widget::Action { verb: "Restore" },
                hair::can_restore(self.character),
            );
        }
        if self.target(row).is_some() {
            let g = &self.groups[row - 1];
            return RowView::new(
                format!("{} ({})", g.name, g.indices.len()),
                Widget::Link,
                true,
            );
        }
        let style = self
            .index(row)
            .and_then(|i| hair::styles(self.character).get(i));
        RowView::new(
            style.map_or("", |s| s.name),
            Widget::Action { verb: "Apply" },
            m.live && style.is_some_and(|s| hair::available(s.id)),
        )
    }
    pub(super) fn press(&self, m: &mut Menu, k: u32) {
        if k != ENTER {
            return;
        }
        if let Some(target) = self.target(m.row) {
            wardrobe::open(m, target)
        } else if m.live && self.sub.is_none() && m.row == 0 {
            if hair::can_restore(self.character) {
                hair::restore()
            } else {
                crate::log(format!(
                    "hair restore char={} path=request result=unavailable reason=no_original_or_busy",
                    engine::outfit_char_name(self.character)
                ));
            }
        } else if m.live
            && let Some(i) = self.index(m.row)
        {
            hair::request(self.character, i)
        }
    }
    pub(super) fn parent(&self) -> Parent {
        match self.sub {
            Some(i) => Parent::Local {
                page: wardrobe::main_page(engine::ClothingType::Hair) - crate::tabs::PLAYER_BASE,
                row: i.checked_add(1).unwrap_or(0),
            },
            None => Parent::Local {
                page: LOCAL_OUTFITS,
                row: OUTFITS_ROWS.iter().position(|&id| id == HAIR_ROW).unwrap(),
            },
        }
    }
}

#[test]
fn hair_pages_cover_each_style_once_and_sort_alphabetically() {
    assert_eq!(style_key("Benedict Halifax - Combover 2"), "combover");
    assert_eq!(style_key("Jason - Flow (2)"), "flow");
    assert_eq!(style_key("Wigsbob Straight L05 #01"), "bob");
    assert_eq!(style_key("Wigslob Wavy L09 #00"), "lob");
    assert_eq!(style_key("Cap Buzz #01"), "buzzcut");
    assert_eq!(style_key("Boobie Ike - Fingerwave"), "fingerwaves");
    assert_eq!(style_key("Pete Galecki - Crew"), "crewcut");
    assert_eq!(style_key("Boxbraid Braided L05 #03"), "boxbraids");
    for (c, n) in [
        (engine::CHAR_HASH_JASON, 289),
        (engine::CHAR_HASH_LUCIA, 316),
    ] {
        let styles = hair::styles(c);
        let list = groups(c);
        // Subcategories are sorted alphabetically with Other last.
        let names: Vec<_> = list.iter().map(|g| g.name).collect();
        let named: Vec<_> = names.iter().copied().filter(|&n| n != "Other").collect();
        let mut sorted_named = named.clone();
        sorted_named.sort_by_key(|s| s.to_ascii_lowercase());
        assert_eq!(named, sorted_named);
        assert_eq!(names.last().copied(), Some("Other"));

        let mut ids = Vec::new();
        for g in list {
            assert!(g.indices.len() >= 3 || g.name == "Other");
            // Entries inside every subcategory (including Other) are sorted alphabetically.
            let entry_names: Vec<_> = g.indices.iter().map(|&i| styles[i].name).collect();
            let mut sorted_entries = entry_names.clone();
            sorted_entries.sort_by(|a, b| {
                a.to_ascii_lowercase()
                    .cmp(&b.to_ascii_lowercase())
                    .then_with(|| a.cmp(b))
            });
            assert_eq!(entry_names, sorted_entries, "unsorted group {}", g.name);
            if g.name == "Other" {
                for &i in &g.indices {
                    let key = style_key(styles[i].name);
                    assert!(
                        g.indices
                            .iter()
                            .filter(|&&j| style_key(styles[j].name) == key)
                            .count()
                            < 3,
                        "{key}"
                    );
                }
            }
            ids.extend_from_slice(&g.indices);
        }
        ids.sort_unstable();
        assert_eq!(ids, (0..n).collect::<Vec<_>>());
    }
}

#[test]
fn outfits_hair_opens_counted_links_and_returns_to_selected_group() {
    let mut m = Menu::fake();
    // Preview mode with outfit_char == 0 defaults to Lucia like wardrobe::List.
    m.page = OUTFITS_PAGE;
    let hair_row = OUTFITS_ROWS.iter().position(|&id| id == HAIR_ROW).unwrap();
    assert_eq!(m.row_view(hair_row).label, "Hair");
    m.row = hair_row;
    m.press(ENTER);
    let root = wardrobe::main_page(engine::ClothingType::Hair);
    assert_eq!(m.page, root);
    assert_eq!(m.row_view(0).label, "Restore Original Hair");
    let row = groups(engine::CHAR_HASH_LUCIA)
        .iter()
        .position(|g| g.name == "Ponytail")
        .unwrap()
        + 1;
    m.row = row;
    assert_eq!(m.row_view(row).label, "Ponytail (47)");
    m.press(ENTER);
    assert_eq!(m.count(), 47);
    assert_eq!(m.row_view(0).label, "Baelux - Ponytail");
    m.press(crate::keys::BACK);
    assert_eq!((m.page, m.row), (root, row));
    m.press(crate::keys::BACK);
    assert_eq!((m.page, m.row), (OUTFITS_PAGE, hair_row));
    // Old NpcHairstyles favourite token migrates to LookHair.
    assert_eq!(decode_page_token("NpcHairstyles"), Some(root));
}
