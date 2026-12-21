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
    label: String,
}
impl Model {
    fn view(&self) -> RowView {
        RowView::new(self.label.clone(), Widget::Action { verb: "SPAWN" }, true)
    }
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
            let first = &self.models[chunk[0]].label;
            let last = &self.models[*chunk.last().unwrap()].label;
            let common = first
                .bytes()
                .zip(last.bytes())
                .take_while(|(a, b)| a == b)
                .count();
            let title = if first == last {
                first.clone()
            } else if common >= 12 {
                format!(
                    "{}...{} - {}",
                    &first[..8],
                    &first[common.saturating_sub(3)..],
                    &last[common.saturating_sub(3)..]
                )
            } else {
                format!("{:.13} - {:.13}", first, last)
            };
            let child = self.child(p, "Models", title);
            self.fill(child, chunk);
        }
    }
    fn build() -> Self {
        let mut c = Self::default();
        c.page("Spawner", Parent::Home);
        c.rows[0].push(Row::Search);
        for line in include_str!("models.tsv").lines() {
            let mut f = line.split('\t');
            let (kind, group, name) = (f.next().unwrap(), f.next().unwrap(), f.next().unwrap());
            let short = name
                .strip_prefix("prop_am_")
                .or_else(|| name.strip_prefix("cs_"))
                .unwrap_or(name);
            let mut words: Vec<_> = short.split('_').collect();
            if kind == "Animals" {
                words.remove(0);
                if name.starts_with("a_c_") {
                    words.remove(0);
                }
            } else if matches!(words[0], "a" | "s" | "g") && words.len() > 4 {
                words.rotate_left(4);
            }
            let label = words.join(" ");
            c.models.push(Model {
                kind,
                group,
                name,
                label,
            });
        }
        for kind in ["People", "Animals", "Objects"] {
            let page = c.child(0, kind, kind.into());
            let mut groups = std::collections::BTreeMap::new();
            for (i, m) in c.models.iter().enumerate().filter(|(_, m)| m.kind == kind) {
                groups.entry(m.group).or_insert_with(Vec::new).push(i);
            }
            for (group, mut ids) in groups {
                ids.sort_by_key(|&i| &c.models[i].label);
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
    let q = q.trim();
    if q.is_empty() {
        return vec![];
    }
    let mut hits: Vec<_> = DATA
        .models
        .iter()
        .enumerate()
        .filter(|(_, m)| {
            q.split_whitespace()
                .all(|w| m.label.contains(w) || m.name.contains(w))
        })
        .collect();
    hits.sort_unstable_by_key(|(_, m)| (!m.label.starts_with(q), m.label.len(), m.name));
    hits.into_iter()
        .take(LIMIT - 1)
        .map(|(i, m)| {
            (
                BASE + i,
                m.label.clone(),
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
}
