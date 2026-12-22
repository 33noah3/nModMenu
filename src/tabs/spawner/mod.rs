//! Model facts only. See research/SPAWNER.md for provenance.
use crate::{core::tab::*, keys::ENTER, menu::Menu, tabs};
use std::sync::{LazyLock, Mutex};
pub static TAB: Browser = Browser;
pub struct Browser;
#[derive(Clone, Default, PartialEq)]
pub struct State;
const BASE: usize = 8_000_000;
const LIMIT: usize = 15;
#[derive(Clone, Copy, Debug)]
pub(crate) enum Command {
    Spawn(&'static str, &'static str),
    Delete(bool),
}
pub(crate) static QUEUE: Mutex<std::collections::VecDeque<Command>> =
    Mutex::new(std::collections::VecDeque::new());
fn submit(c: Command) {
    let mut q = QUEUE.lock().unwrap();
    if q.len() < 16 {
        q.push_back(c)
    } else {
        crate::log(format!("spawner {c:?} path=queue result=busy"))
    }
}
struct Model {
    kind: &'static str,
    group: &'static str,
    name: &'static str,
    label: &'static str,
    folded: String,
}
impl Model {
    fn view(&self) -> RowView {
        RowView::new(self.label, Widget::Action { verb: "SPAWN" }, true).with_i18n_key(MODEL_KEY)
    }
}
pub(crate) const MODEL_KEY: &str = "spawner.model";

fn natural_key(label: &str) -> (&str, usize) {
    if let Some((base, number)) = label.rsplit_once(" #") {
        if let Ok(n) = number.parse() {
            return (base, n);
        }
    }
    (label, 1)
}

fn span(first: &str, last: &str) -> String {
    if first == last {
        return first.to_owned();
    }
    let (base, start) = natural_key(first);
    let (end_base, end) = natural_key(last);
    if base == end_base {
        return format!("{base:.21} #{start} - #{end}");
    }
    let common = first
        .chars()
        .zip(last.chars())
        .take_while(|(a, b)| a == b)
        .count();
    if common < 13 {
        return format!("{first:.15} - {last:.15}");
    }
    // Keep the variant numbers even for long, nearly identical endpoints.
    let tail = |s: &str| {
        let start = common.saturating_sub(3).max(s.chars().count().saturating_sub(11));
        s.chars().skip(start).collect::<String>()
    };
    format!("{first:.8}...{} - {}", tail(first), tail(last))
}

enum Row {
    Search,
    Link(String, usize),
    Item(usize),
    Delete(bool),
}
#[derive(Default)]
struct Catalog {
    models: Vec<Model>,
    pages: Vec<PageDef>,
    rows: Vec<Vec<Row>>,
    parents: Vec<Parent>,
}
impl Catalog {
    fn page(&mut self, name: &'static str, parent: Parent) -> usize {
        let id = self.pages.len();
        self.pages
            .push(PageDef::new(name, "WORLD / SPAWNER", false));
        self.rows.push(vec![]);
        self.parents.push(parent);
        id
    }
    fn child(&mut self, p: usize, name: &'static str, label: String) -> usize {
        let id = self.page(
            name,
            Parent::Local {
                page: p,
                row: self.rows[p].len(),
            },
        );
        self.rows[p].push(Row::Link(label, id));
        id
    }
    fn fill(&mut self, p: usize, ids: &[usize]) {
        if ids.len() <= LIMIT {
            self.rows[p].extend(ids.iter().copied().map(Row::Item));
            return;
        }
        // Keep terminal pages close to full. Use only the distinguishing
        // part of long range endpoints so both remain legible on a row.
        let mut size = LIMIT;
        while ids.len().div_ceil(size) > LIMIT {
            size *= LIMIT;
        }
        for chunk in ids.chunks(size) {
            let first = self.models[chunk[0]].label;
            let last = self.models[*chunk.last().unwrap()].label;
            let title = span(first, last);
            let child = self.child(p, "Models", title);
            self.fill(child, chunk);
        }
    }
    fn build() -> Self {
        let mut c = Self::default();
        c.page("Spawner", Parent::Home);
        c.rows[0].push(Row::Search);
        let mut labels = include_str!("labels.txt").lines();
        for line in include_str!("models.tsv").lines() {
            let mut f = line.split('\t');
            let (kind, group, name) = (f.next().unwrap(), f.next().unwrap(), f.next().unwrap());
            let entry = labels.next().expect("run labels.py to refresh labels.txt");
            let label = if let Some(index) = entry.strip_prefix('@') {
                let model = &tabs::player::model_catalog::MODELS[index.parse::<usize>().unwrap()];
                debug_assert_eq!(model.id, name);
                model.label
            } else {
                entry
            };
            c.models.push(Model {
                kind,
                group,
                name,
                label,
                folded: label.to_ascii_lowercase(),
            });
        }
        for kind in ["People", "Animals", "Objects"] {
            let page = c.child(0, kind, kind.into());
            let mut groups = std::collections::BTreeMap::new();
            for (i, m) in c.models.iter().enumerate().filter(|(_, m)| m.kind == kind) {
                groups.entry(m.group).or_insert_with(Vec::new).push(i);
            }
            for (group, mut ids) in groups {
                ids.sort_by_cached_key(|&i| natural_key(c.models[i].label));
                let sub = c.child(page, group, group.into());
                c.fill(sub, &ids);
            }
        }
        c.rows[0].extend([Row::Delete(false), Row::Delete(true)]);
        c
    }
}
static DATA: LazyLock<Catalog> = LazyLock::new(Catalog::build);
#[cfg(test)]
pub(crate) fn model_label(p: usize, r: usize) -> bool {
    match &DATA.rows[p][r] {
        Row::Item(_) => true,
        Row::Link(_, id) => DATA.pages[*id].name == "Models",
        _ => false,
    }
}
pub(crate) fn root() -> usize {
    let i = tabs::TABS.iter().position(|t| t.id() == "spawner").unwrap();
    tabs::global_page(i, 0)
}
pub(crate) fn search(q: &str) -> Vec<(usize, String, String)> {
    let q = q.trim().to_ascii_lowercase();
    if q.is_empty() {
        return vec![];
    }
    let words: Vec<_> = q.split_whitespace().collect();
    let mut hits: Vec<_> = DATA
        .models
        .iter()
        .enumerate()
        .filter(|(_, m)| {
            words
                .iter()
                .all(|&w| m.folded.contains(w) || m.name.contains(w))
        })
        .collect();
    // Keep breeds ahead of short prop names such as "Dog Toy" for "dog".
    hits.sort_unstable_by_key(|(_, m)| {
        let group = m.group.trim_end_matches('s');
        (
            !m.folded.starts_with(&q),
            m.name != q,
            !group.eq_ignore_ascii_case(&q),
            m.label.len(),
            m.name,
        )
    });
    hits.into_iter()
        .take(LIMIT - 1)
        .map(|(i, m)| {
            (
                BASE + i,
                m.label.to_owned(),
                format!("{} / {}", m.kind, m.group),
            )
        })
        .collect()
}
impl Tab for Browser {
    fn id(&self) -> &'static str {
        "spawner"
    }
    fn projection(&self) -> bool {
        true
    }
    fn pages(&self) -> &'static [PageDef] {
        &DATA.pages
    }
    fn count(&self, _: &Menu, p: usize) -> usize {
        DATA.rows[p].len()
    }
    fn parent(&self, _: &Menu, p: usize) -> Parent {
        DATA.parents[p]
    }
    fn row_view(&self, _: &Menu, p: usize, r: usize) -> RowView {
        match &DATA.rows[p][r] {
            Row::Search => RowView::new("Search", Widget::Link, true),
            Row::Link(s, id) if DATA.pages[*id].name == "Models" => {
                RowView::new(s.clone(), Widget::Link, true).with_i18n_key(MODEL_KEY)
            }
            Row::Link(s, _) => RowView::new(s.clone(), Widget::Link, true),
            Row::Item(i) => DATA.models[*i].view(),
            Row::Delete(all) => RowView::new(
                if *all {
                    "Delete all spawned"
                } else {
                    "Delete last spawned"
                },
                Widget::Action { verb: "DELETE" },
                true,
            ),
        }
    }
    fn index(&self, _: &Menu, p: usize, r: usize) -> usize {
        match DATA.rows[p].get(r) {
            Some(Row::Item(i)) => BASE + i,
            _ => usize::MAX,
        }
    }
    fn fav_target(&self, m: &Menu, p: usize, r: usize) -> Option<crate::menu::Fav> {
        self.current_row_id(m, p, r).map(crate::menu::Fav::Row)
    }
    fn is_action(&self, _: &Menu, id: usize) -> bool {
        self.owns_row(id)
    }
    fn owns_row(&self, id: usize) -> bool {
        (BASE..BASE + DATA.models.len()).contains(&id)
    }
    fn row_view_by_id(&self, _: &Menu, id: usize) -> Option<RowView> {
        Some(DATA.models.get(id.checked_sub(BASE)?)?.view())
    }
    fn row_label(&self, id: usize) -> Option<&'static str> {
        Some(DATA.models.get(id.checked_sub(BASE)?)?.name)
    }
    fn encode_row(&self, id: usize) -> Option<String> {
        Some(format!("row:Spawner.{}", self.row_label(id)?))
    }
    fn decode_row(&self, o: &str, k: &str) -> Option<usize> {
        if o != "Spawner" {
            return None;
        }
        DATA.models
            .iter()
            .position(|m| m.name == k)
            .map(|i| BASE + i)
    }
    fn interact_row(&self, _: &mut Menu, id: usize, key: u32) {
        if key == ENTER && self.owns_row(id) {
            let m = &DATA.models[id - BASE];
            submit(Command::Spawn(m.kind, m.name))
        }
    }
    fn press(&self, m: &mut Menu, tab: usize, p: usize, key: u32) {
        if key != ENTER {
            return;
        }
        let next = match DATA.rows[p][m.row] {
            Row::Search => tabs::search::MODELS,
            Row::Link(_, id) => tabs::global_page(tab, id),
            Row::Item(i) => return self.interact_row(m, BASE + i, key),
            Row::Delete(all) => return submit(Command::Delete(all)),
        };
        m.nav.push((m.page, m.row));
        m.page = next;
        m.row = 0;
        m.top = 0;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn open_search_spawn_and_return() {
        use crate::keys::BACK;
        let mut m = Menu::fake();
        m.page = tabs::WORLD_BASE;
        m.row = 8;
        m.press(ENTER);
        assert_eq!(m.page, root());
        m.press(ENTER);
        assert_eq!(m.page, tabs::search::MODELS);
        for b in b"ALLIGATOR" {
            assert!(m.type_key(*b as u32));
        }
        assert!((2..=LIMIT).contains(&m.count()));
        m.row = 1;
        let fav = m.fav_target_at(1).unwrap();
        assert_eq!(crate::menu::Fav::decode(&fav.encode().unwrap()), Some(fav));
        m.press(ENTER);
        assert!(matches!(
            QUEUE.lock().unwrap().pop_front(),
            Some(Command::Spawn("Animals", _))
        ));
        m.press(BACK);
        assert_eq!(m.page, root());
        m.press(BACK);
        assert_eq!((m.page, m.row), (tabs::WORLD_BASE, 8));
    }
    #[test]
    fn tree_covers_each_key_once() {
        let mut hashes = std::collections::HashSet::new();
        let mut visited = std::collections::HashSet::new();
        let mut todo = vec![0];
        while let Some(p) = todo.pop() {
            assert!(visited.insert(p));
            assert!((1..=LIMIT).contains(&DATA.rows[p].len()));
            for row in &DATA.rows[p] {
                match row {
                    Row::Link(_, child) => todo.push(*child),
                    Row::Item(i) => {
                        let model = &DATA.models[*i];
                        if model.name.starts_with("a_c_") {
                            assert_eq!(model.kind, "Animals");
                        }
                        let key = crate::vehicle_preview::model_hash(model.name);
                        assert_ne!(key, 0);
                        assert!(hashes.insert(key));
                    }
                    _ => {}
                }
            }
        }
        assert_eq!(visited.len(), DATA.pages.len());
        assert_eq!(hashes.len(), DATA.models.len());
    }
    #[test]
    fn search_scoped_and_bounded() {
        assert!(search("").is_empty());
        assert_eq!(search("prop").len(), 14);
        assert!(search("dog").iter().any(|(_, _, p)| p == "Animals / Dogs"));
    }

    #[test]
    fn label_inventory_and_saved_ids() {
        assert_eq!(DATA.models.len(), 16_044);
        assert_eq!(include_str!("labels.txt").lines().count(), DATA.models.len());
        let mut seen = std::collections::HashSet::new();
        for (i, model) in DATA.models.iter().enumerate() {
            let label = model.label;
            assert!(label.is_ascii() && !label.contains('_') && !label.is_empty() && label.trim() == label);
            assert!(label.len() <= 36, "{label}");
            assert!(seen.insert((model.group, &model.folded)), "{label}");
            assert_eq!(model.name, model.name.to_ascii_lowercase());
            assert_eq!(TAB.encode_row(BASE + i).unwrap(), format!("row:Spawner.{}", model.name));
        }
        // Decode persisted keys in a different order from both the table and UI.
        for model in DATA.models.iter().rev().step_by(97) {
            let id = TAB.decode_row("Spawner", model.name).unwrap();
            assert_eq!(DATA.models[id - BASE].name, model.name);
        }
        for row in DATA.rows.iter().flatten() {
            if let Row::Link(title, _) = row {
                assert!(title.chars().count() <= 36, "{title}");
            }
        }
    }

    #[test]
    fn variants_and_spans() {
        assert_eq!(span("Recycling Bin", "Recycling Bin #15"), "Recycling Bin #1 - #15");
        assert!(natural_key("Bin #2") < natural_key("Bin #10"));
        assert!(natural_key("Bin") < natural_key("Bin #2"));
        let title = span("Caf\u{e9} Terrace Table #2", "Caf\u{e9} Terrace Table #10");
        assert!(title.contains("#2") && title.contains("#10"));
    }

    #[test]
    fn representative_names() {
        for (name, label) in [
            ("prop_am_clutter_wall_01a", "Wall Clutter"),
            ("prop_am_clutter_desk_04a", "Desk Clutter #5"),
            ("prop_am_clutter_workshop_02a", "Workshop Clutter"),
            ("prop_am_tool_trolley_01a", "Tool Trolley"),
            ("prop_am_conv_food_tin_pack_01c", "Food Tin Pack"),
            ("prop_am_drinkable_soft_drink_01a", "Soft Drink"),
            ("a_m_x_kl_boatpop_mixed_mixed_mid_00", "Boater (Male)"),
            ("a_f_o_beach_00", "Beachgoer (Female)"),
            ("a_f_x_aa_beachpop_swim_mixed_low_00", "Beachgoer Swimwear (Female)"),
            ("a_f_x_aa_touristbeachpop_mixed_mixed_high_00", "Beach Tourist (Female)"),
            ("a_m_y_aa_touristeuro_nightlife_mixed_mid_00", "European Tourist (Male)"),
            ("a_f_x_aa_touristgeneral_mixed_mixed_high_00", "Tourist (Female) #4"),
            ("a_f_o_ca_touristsnowbird_mixed_mixed_mid_00", "Snowbird Tourist (Female)"),
            ("a_f_x_aa_vagrantshirtless_mixed_mixed_low_00", "Shirtless Wanderer (Female)"),
            ("s_m_x_aa_junkyardstaffrural_00", "Rural Junkyard Staff (Male)"),
            ("a_c_goosecanada_01", "Canada Goose"),
            ("crb_eagle_bald_m_01", "Bald Eagle (Male) #2"),
            ("crf_barracuda_great_m_00", "Great Barracuda (Male)"),
            ("crm_whale_humpback_m_01", "Humpback Whale (Male) #2"),
            ("crr_turtle_seagreen_m_00", "Green Sea Turtle (Male)"),
            ("a_c_crawfish_01", "Crawfish"),
            ("prop_am_fence_chainlink_01a", "Chain-Link Fence"),
            ("prop_am_fence_chainlink_03d_nc", "Chain-Link Fence #54"),
            ("prop_am_fencetech_chainlink_01_0m5", "Chain-Link Fence (0.5 m)"),
            ("prop_am_door_jason_slidingrear_01a", "Jason Rear Sliding Door"),
            ("prop_am_champagne_bleuterd_bottle_01e", "Champagne Bottle (Bleuter'd) #4"),
            ("prop_am_bin_recycle_01a", "Recycling Bin"),
            ("prop_am_food_hotdog_01a", "Hot Dog"),
            ("prop_am_table_picnic_01a", "Picnic Table"),
            ("prop_am_walllight_01a", "Wall Light #2"),
            ("prop_am_firehydrant_01a", "Fire Hydrant"),
            ("prop_am_sign_beach_rules_02a", "Beach Rules Sign"),
            ("prop_am_tool_hammer_01a", "Hammer"),
            ("prop_am_wheelbarrow_01a", "Wheelbarrow"),
            ("a_f_x_aa_genpopshabby_casual_mixed_low_00", "Worn Casual Wear (Female)"),
            ("g_m_m_m7mara_grd_00", "M7 Mara Guard (Male)"),
            ("cs_dirtycop_01", "Dirty Cop"),
            ("cs_abe_gonzales", "Abe Gonzales"),
            ("s_f_x_bv_policeambient_00", "Police Officer (Female)"),
            ("s_f_x_aa_airlineattendant_00", "Airline Attendant (Female)"),
            ("s_f_x_yh_yhotelstaffconcierge_00", "Hotel Concierge (Female)"),
            ("a_f_o_aa_touristinternational_swim_mixed_mid_00", "International Tourist (Female)"),
            ("a_f_x_aa_mountainbiker_sport_mixed_mid_00", "Mountain Biker Sport (Female)"),
            ("s_f_x_aa_baristacuban_00", "Cuban Barista (Female)"),
            ("ie_gsshp_f_00", "Encounter Extra Gsshp (Female)"),
            ("m_air_beach_f_00", "Extra - Beach Air (Female)"),
            ("a_c_alligator_01", "Alligator"),
        ] {
            let id = TAB.decode_row("Spawner", name).unwrap();
            let model = &DATA.models[id - BASE];
            assert_eq!(model.label, label, "{name}");
            let mut view = model.view();
            crate::i18n::translate_row_view(crate::i18n::Language::De, &mut view);
            assert_eq!(view.label, label);
        }
    }

    #[test]
    fn search_names_and_raw_ids() {
        for q in ["bIN RECYCLING", "PROP_AM_BIN_RECYCLE_01A", "01A BIN_recycle"] {
            assert!(search(q).iter().any(|(_, label, _)| label == "Recycling Bin"), "{q}");
        }
        assert!(search("RECYCLING")[0].1.starts_with("Recycling"));
    }
}
