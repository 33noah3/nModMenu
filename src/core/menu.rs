use crate::core::tab::{HomeEntry, HomeGroup, HomeStyle, Parent, RowView, Widget};
use crate::i18n::{ButtonIcons, ConnectedPad, Language, PadStyle};
use crate::{keys::*, pad::PadCombo};

pub const HOME_PAGE: usize = 0;

/// Height of a section header row (shared by all tabs); same gap and style as BROWSE on Home.
/// A header occupies one viewport slot, exactly like a selectable row, so every
/// scroll position fills the fixed-height panel with whole entries and no gap.
pub const HEADER_H: f32 = crate::ui::ROW;
/// Selectable rows shown at once; Home shows 9 so the MENU area is visible without scrolling.
pub fn page_rows(m: &Menu) -> usize {
    if m.page == HOME_PAGE { 9 } else { 8 }
}

/// Menu size: Standard is the previous size x 0.70; Small/Large are relative to Standard.
pub const STANDARD_FACTOR: f32 = 0.70;
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum MenuScale {
    Small,
    #[default]
    Standard,
    Large,
}
impl MenuScale {
    pub const ALL: [MenuScale; 3] = [Self::Small, Self::Standard, Self::Large];
    pub fn factor(self) -> f32 {
        STANDARD_FACTOR
            * match self {
                Self::Small => 0.85,
                Self::Standard => 1.0,
                Self::Large => 1.2,
            }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Small => "Small",
            Self::Standard => "Standard",
            Self::Large => "Large",
        }
    }
    pub fn parse(s: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|m| m.label().eq_ignore_ascii_case(s.trim()))
            .unwrap_or_default()
    }
    pub fn step(self, forward: bool) -> Self {
        let i = Self::ALL.iter().position(|&m| m == self).unwrap_or(1);
        Self::ALL[(i + if forward { 1 } else { Self::ALL.len() - 1 }) % Self::ALL.len()]
    }
}

/// One item of a page layout: a non-selectable section header or a selectable row.
/// `Row(r)` holds the page-local selectable row index (0..count).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Entry {
    Header(&'static str),
    Row(usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fav {
    /// Default identity. Global page is session-local, label fingerprint is stable.
    Local(usize, u64),
    /// A global page id (resolved through the tab registry).
    Page(usize),
    /// A global row id (owned by exactly one tab).
    Row(usize),
}
// FNV-1a is fixed across compiler versions. Only the hex representation is
// persisted, so punctuation in labels cannot break comma-separated INI lists.
fn fingerprint(label: &str) -> u64 {
    label.bytes().fold(0xcbf29ce484222325, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100000001b3)
    })
}
fn page_key(page: usize) -> Option<String> {
    let (t, p) = crate::tabs::resolve_page(page)?;
    let tab = crate::tabs::TABS[t];
    (!tab.projection()).then(|| format!("{}.{:016x}", tab.id(), fingerprint(tab.page_key_name(p))))
}
impl Fav {
    pub fn local(page: usize, label: &str) -> Self {
        Self::Local(page, fingerprint(label))
    }
    /// Use Menu::focused_fav_target for keybinds too. Persist only encode(),
    /// never registry positions. Override Tab::fav_target for duplicate or
    /// translated labels, or to retain an existing token across a rename.
    pub fn for_row(
        tab: &dyn crate::core::tab::Tab,
        m: &Menu,
        page: usize,
        local: usize,
        row: usize,
        view: &RowView,
    ) -> Option<Self> {
        if view.label.is_empty() || matches!(view.widget, Widget::EmptyHint) || !tab.favoritable(m, local, row) {
            return None;
        }
        tab.fav_target(m, local, row)
            .or_else(|| (!tab.projection()).then(|| Self::local(page, &view.label)))
    }
    fn locate(m: &Menu, page: usize, hash: u64) -> Option<(usize, usize, usize)> {
        let (t, p) = crate::tabs::resolve_page(page)?;
        let tab = crate::tabs::TABS[t];
        if tab.projection() {
            return None;
        }
        tab.entries(m, p).into_iter().find_map(|e| {
            let Entry::Row(r) = e else { return None };
            (fingerprint(&tab.row_view(m, p, r).label) == hash).then_some((t, p, r))
        })
    }
    pub fn view(self, m: &Menu) -> RowView {
        match self {
            Self::Page(p) => RowView::new(page_name(p), Widget::Link, true),
            Self::Row(i) => m
                .row_view_by_id(i)
                .unwrap_or_else(|| RowView::new(m.row_label(i), Widget::Plain, true)),
            Self::Local(page, h) => Self::locate(m, page, h)
                .map(|(t, p, r)| crate::tabs::TABS[t].row_view(m, p, r))
                .unwrap_or_else(|| RowView::new(page_name(page), Widget::Plain, false)),
        }
    }
    /// Invoke from a projected list, preserving its cursor and Back destination.
    pub fn activate(self, m: &mut Menu, key: u32) {
        self.activate_named(m,key,None)
    }
    pub(crate) fn activate_named(
        self,
        m: &mut Menu,
        key: u32,
        binding: Option<(&str, &'static str)>,
    ) {
        let origin = (m.page, m.row, m.top);
        let depth = m.nav.len();
        let path = m.live.then(|| {
            if let Some((path, _)) = binding {
                return format!("keybind {} {path}", self.encode().unwrap());
            }
            let parent = m
                .active_tab()
                .and_then(|tab| tab.subtitle(m, m.row))
                .unwrap_or(m.page_name());
            format!("{} / {}", parent, self.view(m).label)
        });
        match self {
            Self::Page(p) if key == ENTER => m.enter_page(p),
            Self::Row(i) => {
                if let Some((_, source)) = binding {
                    m.interact_bound_row(i, key, source);
                } else {
                    m.interact_row(i, key);
                }
            }
            Self::Local(page, h) => {
                let Some((t, p, r)) = Self::locate(m, page, h) else {
                    return;
                };
                m.page = page;
                m.row = r;
                m.top = r.saturating_sub(7);
                crate::tabs::TABS[t].press(m, t, p, key);
                if m.page == page {
                    (m.page, m.row, m.top) = origin;
                }
            }
            _ => return,
        }
        if let Some(path) = path {
            let result = self.view(m);
            crate::log(format!(
                "menu {path} key={key} available={} result={:?} page={}",
                result.available,
                result.widget,
                m.page_name()
            ));
        }
        if m.page != origin.0 {
            m.nav.truncate(depth);
            m.nav.push((origin.0, origin.1));
            m.last_nav = NavCue(Some(PageNav::Enter));
        }
    }

    pub fn encode(self) -> Option<String> {
        match self {
            Fav::Local(p, h) => Some(format!("item:{}.{h:016x}", page_key(p)?)),
            Fav::Page(p) => match crate::tabs::encode_page_token(p) {
                Some(name) => Some(format!("page:{name}")),
                None => Some(format!("section:{}", page_key(p)?)),
            },
            Fav::Row(i) => crate::tabs::encode_row_token(i),
        }
    }
    pub fn decode(token: &str) -> Option<Self> {
        let token = token.trim();
        if let Some((kind, rest)) = token.split_once(':')
            && matches!(kind, "item" | "section")
        {
            let (name, hash) = if kind == "item" {
                let (name, h) = rest.rsplit_once('.')?;
                (name, Some(u64::from_str_radix(h, 16).ok()?))
            } else {
                (rest, None)
            };
            let page = (1..)
                .take_while(|&p| crate::tabs::resolve_page(p).is_some())
                .find(|&p| page_key(p).as_deref() == Some(name))
                .or_else(|| crate::tabs::decode_section_alias(name))?;
            return Some(hash.map_or(Self::Page(page), |h| Self::Local(page, h)));
        }
        if let Some(p) = token.strip_prefix("page:") {
            return crate::tabs::decode_page_token(p);
        }
        if let Some(rest) = token.strip_prefix("row:")
            && let Some((owner, key)) = rest.split_once('.')
        {
            return crate::tabs::decode_row_token(owner, key).map(Fav::Row);
        }
        None
    }
}
pub fn encode_favorites(list: &[Fav]) -> String {
    list.iter()
        .filter_map(|f| f.encode())
        .collect::<Vec<_>>()
        .join(",")
}
pub fn decode_favorites(s: &str) -> Vec<Fav> {
    let mut out = Vec::new();
    for part in s.split(',') {
        if let Some(fav) = Fav::decode(part)
            && !out.contains(&fav)
        {
            out.push(fav);
        }
    }
    out
}
pub fn number(v: f64) -> String {
    format!("{v:.3}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .into()
}

/// Semantic navigation action that caused a page change.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PageNav {
    Enter,
    Back,
    SiblingNext,
    SiblingPrev,
}

impl PageNav {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Enter => "enter",
            Self::Back => "back",
            Self::SiblingNext => "sibling_next",
            Self::SiblingPrev => "sibling_prev",
        }
    }
}

/// Latest page-navigation hint on `Menu`. Excluded from `Menu` equality so
/// cursor/dirty/snapshot comparisons remain unaffected.
#[derive(Clone, Copy, Default, Debug)]
pub struct NavCue(pub Option<PageNav>);

impl PartialEq for NavCue {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// Classifies the key press that moved the menu from `from_page` to `to_page`.
pub fn classify_nav(key: u32, from_page: usize, to_page: usize) -> PageNav {
    match key {
        BACK | ESC => PageNav::Back,
        RIGHT => PageNav::SiblingNext,
        LEFT => PageNav::SiblingPrev,
        ENTER => PageNav::Enter,
        _ if to_page == HOME_PAGE || to_page < from_page => PageNav::Back,
        _ => PageNav::Enter,
    }
}

#[derive(Clone, PartialEq)]
pub struct Menu {
    pub binds: crate::core::binds::Binds,
    pub page: usize,
    pub row: usize,
    pub top: usize,
    pub favorites: Vec<Fav>,
    pub fav_dirty: bool,
    pub toggle_key: u32,
    pub pad_combo: PadCombo,
    pub menu_scale: MenuScale,
    pub language: Language,
    pub button_icons: ButtonIcons,
    pub remember_options: bool,
    /// Brand of a detected connected controller, used only by `ButtonIcons::Auto`.
    pub detected_pad: Option<ConnectedPad>,
    pub capturing_key: bool,
    pub using_pad: bool,
    pub live: bool,
    /// Back-navigation stack for nested pages (kept across close/open).
    pub nav: Vec<(usize, usize)>,
    /// Semantic action behind the most recent page change (drives page transition direction).
    pub last_nav: NavCue,
    /// Validated newer release tag from the background update check, if any.
    /// Drives the top Home update banner; None keeps Home exactly as before.
    pub update_tag: Option<String>,
    pub tabs: crate::tabs::States,
}
impl Menu {
    pub fn fake() -> Self {
        Self {
            binds: Default::default(),
            page: HOME_PAGE,
            row: 0,
            top: 0,
            favorites: Vec::new(),
            fav_dirty: false,
            toggle_key: DEFAULT_TOGGLE,
            pad_combo: PadCombo::RbLeft,
            menu_scale: MenuScale::default(),
            language: Language::default(),
            button_icons: ButtonIcons::default(),
            remember_options: true,
            detected_pad: None,
            capturing_key: false,
            using_pad: false,
            live: false,
            nav: Vec::new(),
            last_nav: NavCue(None),
            update_tag: None,
            tabs: crate::tabs::States::default(),
        }
    }
    /// Validated update tag currently shown as the top Home row.
    pub fn home_banner(&self) -> Option<&str> {
        self.update_tag
            .as_deref()
            .filter(|tag| crate::core::update::validate_tag(tag))
    }
    fn home_banner_offset(&self) -> usize {
        usize::from(self.home_banner().is_some())
    }
    pub fn home_banner_is_row(&self, row: usize) -> bool {
        row == 0 && self.home_banner().is_some()
    }
    /// Adds/replaces/clears the Home update banner. Invalid tags are rejected.
    /// When the banner appears or disappears while Home is visible, the cursor
    /// and scroll shift by one so the selected row stays the same item.
    pub fn set_update_notice(&mut self, tag: Option<String>) -> bool {
        use crate::core::update::{current_version, is_newer, validate_tag};
        let tag = tag.filter(|t| validate_tag(t) && is_newer(t, &current_version()));
        if self.update_tag == tag {
            return tag.is_some();
        }
        let had = self.update_tag.is_some();
        let has = tag.is_some();
        if self.page == HOME_PAGE && had != has {
            if has {
                self.row = self.row.saturating_add(1);
            } else {
                self.row = self.row.saturating_sub(1);
            }
            self.update_tag = tag;
            self.clamp_cursor();
        } else {
            self.update_tag = tag;
        }
        self.update_tag.is_some()
    }

    /// Glyph style actually drawn for controller hints.
    pub fn pad_style(&self) -> PadStyle {
        self.button_icons.resolve(self.detected_pad)
    }
    /// Re-reads the connected pad brand. Returns the old/new style when Auto
    /// resolved to a different style, so the caller can log one line.
    pub fn refresh_detected_pad(&mut self) -> Option<(PadStyle, PadStyle)> {
        let before = self.pad_style();
        self.detected_pad = crate::pad::detect_connected_pad();
        let after = self.pad_style();
        (before != after).then_some((before, after))
    }
    pub fn active_tab(&self) -> Option<&'static dyn crate::core::tab::Tab> {
        Some(crate::tabs::TABS[self.tab_page()?.0])
    }
    pub fn typing(&self) -> bool {
        !self.capturing_key && self.active_tab().is_some_and(|tab| tab.typing(self))
    }
    pub fn type_key(&mut self, k: u32) -> bool {
        !self.capturing_key
            && self
                .active_tab()
                .is_some_and(|tab| tab.typing(self) && tab.type_key(self, k))
    }
    #[cfg(test)]
    pub fn home_index(&self, label: &str) -> usize {
        (0..self.home_count())
            .find(|&r| self.home_name(r) == label)
            .unwrap()
    }
    fn tab_page(&self) -> Option<(usize, usize)> {
        crate::tabs::resolve_page(self.page)
    }

    /// Active Home entries in registry order: (registry tab index, entry).
    pub fn home_entries(&self) -> Vec<(usize, HomeEntry)> {
        crate::tabs::TABS
            .iter()
            .enumerate()
            .flat_map(|(i, tab)| {
                let on = tab.home_active(self);
                [tab.home(), tab.home_extra()]
                    .into_iter()
                    .flatten()
                    .filter(move |_| on)
                    .map(move |h| (i, h))
            })
            .collect()
    }
    /// First Home row of the MENU area (Settings), or the row count if none.
    pub fn home_menu_start(&self) -> usize {
        let off = self.home_banner_offset();
        let e = self.home_entries();
        e.iter()
            .position(|(t, _)| crate::tabs::TABS[*t].home_group() == HomeGroup::Menu)
            .map_or(e.len() + off, |p| p + off)
    }
    pub fn home_count(&self) -> usize {
        self.home_entries().len() + self.home_banner_offset()
    }
    pub fn home_name(&self, row: usize) -> &'static str {
        let off = self.home_banner_offset();
        if off == 1 && row == 0 {
            return crate::core::update::UPDATE_LABEL;
        }
        self.home_entries()
            .get(row.saturating_sub(off))
            .map(|(_, h)| h.label)
            .unwrap_or("")
    }
    pub fn home_enter_page(&self, row: usize) -> Option<usize> {
        let off = self.home_banner_offset();
        let (tab, entry) = self.home_entries().get(row.checked_sub(off)?).copied()?;
        Some(crate::tabs::global_page(tab, entry.target_page))
    }
    fn home_page_target(&self, row: usize) -> Option<Fav> {
        let off = self.home_banner_offset();
        let (tab, entry) = self.home_entries().get(row.checked_sub(off)?).copied()?;
        entry
            .favoritable
            .then(|| Fav::Page(crate::tabs::global_page(tab, entry.target_page)))
    }
    pub fn page_name(&self) -> &'static str {
        page_name(self.page)
    }
    /// Full path from the home page, e.g. "MODS / VEHICLES / SUPER", built from the tabs' parents.
    pub fn breadcrumb(&self) -> String {
        let mut names = Vec::new();
        let mut page = self.page;
        while page != HOME_PAGE && names.len() < 8 {
            names.push(page_name(page).to_ascii_uppercase());
            page = self.parent_of(page).0;
        }
        names.push("MODS".to_string());
        names.reverse();
        names.join(" / ")
    }
    pub fn is_favorited(&self, target: Fav) -> bool {
        self.favorites.contains(&target)
    }
    pub fn fav_target_at(&self, row: usize) -> Option<Fav> {
        if self.page == HOME_PAGE {
            self.home_page_target(row)
        } else if let Some((tab, local)) = self.tab_page() {
            let owner = crate::tabs::TABS[tab];
            if row >= owner.count(self, local) {
                return None;
            }
            if !owner.favoritable(self, local, row) {
                return None;
            }
            if owner.projection() {
                return owner.fav_target(self, local, row);
            }
            Fav::for_row(
                owner,
                self,
                self.page,
                local,
                row,
                &owner.row_view(self, local, row),
            )
        } else {
            None
        }
    }
    /// Page-local cursor for tabs whose behavior is driven by focus hooks.
    /// Search and Favorites project the original selection onto their lists.
    #[cfg(any(feature = "soundtest", feature = "vehpreview"))]
    pub fn source_row(&self, page: usize) -> Option<usize> {
        if self.page == page {
            return Some(self.row);
        }
        if !self.active_tab()?.projection() {
            return None;
        }
        let Fav::Local(p, h) = self.focused_fav_target()? else {
            return None;
        };
        if p != page {
            return None;
        }
        Some(Fav::locate(self, p, h)?.2)
    }
    pub fn focused_fav_target(&self) -> Option<Fav> {
        self.fav_target_at(self.row)
    }
    /// Home row status kept for tests/back-compat (Weapons row reports its switches).
    pub fn status(&self, home_row: usize) -> Option<bool> {
        let off = self.home_banner_offset();
        let (tab, _) = self.home_entries().get(home_row.checked_sub(off)?).copied()?;
        crate::tabs::TABS[tab].home_status(self)
    }
    pub fn count(&self) -> usize {
        if self.page == HOME_PAGE {
            self.home_count()
        } else if let Some((tab, local)) = self.tab_page() {
            crate::tabs::TABS[tab].count(self, local)
        } else {
            0
        }
    }
    pub fn entries(&self) -> Vec<Entry> {
        if self.page == HOME_PAGE {
            let base = self.home_entries().len();
            let off = self.home_banner_offset();
            let count = self.home_count();
            let (browse, menu) = ((2.min(base) + off).min(count), self.home_menu_start());
            let mut out = Vec::new();
            for r in 0..count {
                if r == browse && r < menu {
                    out.push(Entry::Header("Browse"));
                }
                if r == menu {
                    out.push(Entry::Header("Menu"));
                }
                out.push(Entry::Row(r));
            }
            return out;
        }
        if let Some((tab, local)) = self.tab_page() {
            return crate::tabs::TABS[tab].entries(self, local);
        }
        Vec::new()
    }
    pub fn index(&self, row: usize) -> usize {
        if self.page == HOME_PAGE {
            0
        } else if let Some((tab, local)) = self.tab_page() {
            crate::tabs::TABS[tab].index(self, local, row)
        } else {
            0
        }
    }
    pub fn row_view(&self, row: usize) -> RowView {
        if self.page == HOME_PAGE {
            if self.home_banner_is_row(row) {
                let version = self.home_banner().unwrap_or_default().to_string();
                return RowView::new(
                    crate::core::update::UPDATE_LABEL,
                    Widget::HomeUpdate { version },
                    true,
                );
            }
            let off = self.home_banner_offset();
            let entries = self.home_entries();
            let Some(&(_, entry)) = entries.get(row.checked_sub(off).unwrap_or(usize::MAX)) else {
                return RowView::new("", Widget::Plain, true);
            };
            let widget = match entry.style {
                HomeStyle::FavoritesStar => Widget::HomeFavorites {
                    count: self.favorites.len(),
                },
                HomeStyle::NoStarLink => Widget::LinkNoStar,
                HomeStyle::Search => Widget::HomeSearch,
                HomeStyle::Normal => Widget::Link,
            };
            return RowView::new(entry.label, widget, true);
        }
        if let Some((tab, local)) = self.tab_page() {
            return crate::tabs::TABS[tab].row_view(self, local, row);
        }
        RowView::new("", Widget::Plain, true)
    }
    pub fn row_view_by_id(&self, row_id: usize) -> Option<RowView> {
        for tab in crate::tabs::TABS {
            if tab.owns_row(row_id) {
                return tab.row_view_by_id(self, row_id);
            }
        }
        None
    }
    pub fn value_at(&self, row_id: usize) -> Option<f64> {
        for tab in crate::tabs::TABS {
            if tab.owns_row(row_id) {
                return tab.value_at(self, row_id);
            }
        }
        None
    }
    pub fn row_label(&self, row_id: usize) -> &'static str {
        for tab in crate::tabs::TABS {
            if let Some(label) = tab.row_label(row_id) {
                return label;
            }
        }
        ""
    }
    pub fn is_action_row(&self, row_id: usize) -> bool {
        for tab in crate::tabs::TABS {
            if tab.owns_row(row_id) {
                return tab.is_action(self, row_id);
            }
        }
        false
    }
    pub fn interact_row(&mut self, row_id: usize, key: u32) {
        for tab in crate::tabs::TABS {
            if tab.owns_row(row_id) {
                tab.interact_row(self, row_id, key);
                return;
            }
        }
    }
    pub fn interact_bound_row(&mut self, row_id: usize, key: u32, source: &'static str) {
        for tab in crate::tabs::TABS {
            if tab.owns_row(row_id) {
                tab.interact_bound_row(self, row_id, key, source);
                return;
            }
        }
    }
    /// True when Enter currently points at an available action row (any tab).
    pub fn current_row_is_action(&self) -> bool {
        let view = self.row_view(self.row);
        if !view.available || view.read_only {
            return false;
        }
        if matches!(view.widget, Widget::Action { .. }) {
            return true;
        }
        let Some((tab, local)) = self.tab_page() else {
            return false;
        };
        let Some(row_id) = crate::tabs::TABS[tab].current_row_id(self, local, self.row) else {
            return false;
        };
        self.is_action_row(row_id) && self.value_at(row_id).is_some()
    }
    pub fn prepare_open(&mut self) {
        self.capturing_key = false;
        self.last_nav = NavCue(None);
        self.clamp_cursor();
    }
    /// Combined dirty state of favorites and all tabs (for the save timer).
    pub fn dirty_stamp(&self) -> u64 {
        let mut h = 1469598103934665603u64 ^ (self.fav_dirty as u64);
        for (i, tab) in crate::tabs::TABS.iter().enumerate() {
            h ^= (tab.dirty_state(self)).rotate_left((i as u32 * 7) % 63);
            h = h.wrapping_mul(1099511628211);
        }
        h
    }
    pub(crate) fn clamp_cursor(&mut self) {
        let n = self.count();
        if n == 0 {
            self.row = 0;
            self.top = 0;
        } else {
            self.row = self.row.min(n - 1);
            let shown = page_rows(self).max(1);
            let min_top = self.row.saturating_sub(shown - 1);
            let max_top = self.row.min(n.saturating_sub(shown));
            self.top = self.top.clamp(min_top, max_top);
        }
    }
    fn enter_page(&mut self, page: usize) {
        self.page = page;
        self.row = 0;
        self.top = 0;
    }
    pub(crate) fn parent_of(&self, page: usize) -> (usize, usize) {
        if page == HOME_PAGE {
            return (HOME_PAGE, 0);
        }
        let Some((tab, local)) = crate::tabs::resolve_page(page) else {
            return (HOME_PAGE, 0);
        };
        match crate::tabs::TABS[tab].parent(self, local) {
            Parent::Home => {
                let off = self.home_banner_offset();
                let entries = self.home_entries();
                let home_row = entries
                    .iter()
                    .position(|(t, h)| *t == tab && h.target_page == local)
                    .or_else(|| entries.iter().position(|(t, _)| *t == tab))
                    .unwrap_or(0);
                (HOME_PAGE, home_row + off)
            }
            Parent::Local { page, row } => (crate::tabs::global_page(tab, page), row),
        }
    }
    fn go_back(&mut self) {
        if let Some((prev_page, prev_row)) = self.nav.pop() {
            self.page = prev_page;
            self.row = prev_row;
            self.top = 0;
            self.clamp_cursor();
        } else {
            let (page, row) = self.parent_of(self.page);
            self.page = page;
            self.row = row;
            self.top = 0;
        }
        if let Some((tab, _)) = self.tab_page() {
            crate::tabs::TABS[tab].on_back(self);
        }
    }
    pub fn press(&mut self, k: u32) -> bool {
        if self.capturing_key && k != ENTER {
            self.capturing_key = false;
            return false;
        }
        if crate::tabs::weapons::workbench_page(self.page) && !self.typing() {
            // LB/RB (and keyboard F/K on workbench rows) only switch the tabs
            // visibly shown on the current page: Modify toggles Components /
            // Design; single-tab Armory/Presets pages stay put. Pad Y/X keep
            // their normal roles instead of switching tabs.
            if matches!(k, TAB_PREV | TAB_NEXT) {
                crate::tabs::weapons::switch_bench_tab(self, k == TAB_NEXT);
                return false;
            }
            if matches!(k, FAV | BIND) && !self.using_pad {
                crate::tabs::weapons::switch_bench_tab(self, k == BIND);
                return false;
            }
        }
        if self.bind_press(k){return false}
        let from_page = self.page;
        let n = self.count();
        match k {
            BACK if self.page == HOME_PAGE => return true,
            BACK => {
                self.capturing_key = false;
                self.go_back();
            }
            UP | DOWN if n > 0 => {
                if let Some((tab, local)) = self.tab_page()
                    && crate::tabs::TABS[tab].navigate(self, local, k)
                {
                    return false;
                }
                self.row = (self.row + if k == UP { n - 1 } else { 1 }) % n;
                let shown = page_rows(self).max(1);
                let min_top = self.row.saturating_sub(shown - 1);
                let max_top = self.row.min(n.saturating_sub(shown));
                self.top = self.top.clamp(min_top, max_top);
            }
            FAV => {
                if let Some(target) = self.focused_fav_target() {
                    if let Some(pos) = self.favorites.iter().position(|&f| f == target) {
                        self.favorites.remove(pos);
                    } else {
                        self.favorites.push(target);
                    }
                    self.fav_dirty = true;
                    if self.live {
                        crate::log(format!(
                            "favorite {} / {} pinned={}",
                            self.breadcrumb(),
                            target.view(self).label,
                            self.is_favorited(target)
                        ));
                    }
                    if self.active_tab().is_some_and(|tab| tab.projection()) {
                        self.clamp_cursor();
                    }
                }
            }
            ENTER if self.page == HOME_PAGE => {
                if self.home_banner_is_row(self.row) {
                    if let Some(tag) = self.home_banner() {
                        crate::core::update::open_release_tag(tag);
                    }
                } else if let Some(page) = self.home_enter_page(self.row) {
                    self.nav.clear();
                    self.enter_page(page);
                }
            }
            LEFT | RIGHT | ENTER => {
                if let Some((tab, local)) = self.tab_page() {
                    crate::tabs::TABS[tab].press(self, tab, local, k);
                }
            }
            _ => {}
        }
        if self.page != from_page {
            self.last_nav = NavCue(Some(classify_nav(k, from_page, self.page)));
        }
        false
    }

    pub fn load_settings(&mut self) {
        let Some(dir) = crate::core::log::DIR.get() else {
            return;
        };
        let path = dir.join("ModMenu.ini");
        self.load_settings_from(&path);
    }

    /// Loads startup settings from `path`, gating persisted feature tabs on
    /// Settings > Remember Options. Returns `(restored, skipped)` persisted
    /// feature-option key counts.
    pub fn load_settings_from(&mut self, path: &std::path::Path) -> (usize, usize) {
        let remember = crate::ini::remember_options(path);
        self.remember_options = remember;
        let feature_keys = count_feature_keys(path);
        let mut order: Vec<usize> = (0..crate::tabs::TABS.len()).collect();
        order.sort_by_key(|&i| crate::tabs::TABS[i].load_priority());
        for &i in &order {
            let tab = crate::tabs::TABS[i];
            // Menu settings, favorites and saved Teleport locations always load;
            // feature tabs (switches/choices/sliders) only when Remember Options is ON.
            if remember || tab.always_load() {
                tab.load(self, path);
            }
        }
        if !remember {
            // Game-derived story-outfit memory is not a feature option and is always kept.
            crate::tabs::player::story_outfit::load(path);
        }
        match crate::ini::section_values(path, "Keybinds") {
            Ok(values) => self.load_binds(values),
            Err(e) => crate::log(format!("Keybinds: {e}")),
        }
        let (restored, skipped) = if remember {
            (feature_keys, 0)
        } else {
            (0, feature_keys)
        };
        crate::log(format!(
            "ui: remember_options={} restored={restored} skipped={skipped}",
            if remember { "on" } else { "off" }
        ));
        (restored, skipped)
    }
    pub fn refresh(&mut self) {
        for tab in crate::tabs::TABS {
            tab.refresh(self);
        }
    }
    pub fn save(&mut self) -> bool {
        let Some(dir) = crate::core::log::DIR.get() else {
            return false;
        };
        self.save_to(&dir.join("ModMenu.ini"))
    }
    /// Flushes pending tab/favourite/keybind changes into the given ini atomically.
    pub fn save_to(&mut self, path: &std::path::Path) -> bool {
        let fav_dirty = self.fav_dirty;
        if !fav_dirty && !crate::tabs::any_dirty(self) {
            return true;
        }
        let mut order: Vec<usize> = (0..crate::tabs::TABS.len()).collect();
        order.sort_by_key(|&i| crate::tabs::TABS[i].save_priority());
        let result = crate::ini::update(path, |s| {
            for &i in &order {
                crate::tabs::TABS[i].save(self, s);
            }
        });
        match result {
            Ok(()) => {
                self.fav_dirty = false;
                crate::tabs::clear_all_dirty(self);
                true
            }
            Err(e) => {
                crate::log(format!("ModMenu.ini: {e}"));
                false
            }
        }
    }
}

/// Feature INI sections whose startup restoration is gated by Settings > Remember Options.
const FEATURE_SECTIONS: &[&str] = &[
    "Player",
    "FirstPerson",
    "Weapons",
    "Vehicles",
    "World",
    "Animations",
    "Freecam",
    "NoClip",
    "LongGunCarry",
    "ClothingHider",
];

fn count_feature_keys(path: &std::path::Path) -> usize {
    FEATURE_SECTIONS
        .iter()
        .filter_map(|section| crate::ini::section_values(path, section).ok())
        .map(|entries| entries.len())
        .sum()
}

pub fn page_name(page: usize) -> &'static str {
    if page == HOME_PAGE {
        return "Mods";
    }
    let Some((tab, local)) = crate::tabs::resolve_page(page) else {
        return "";
    };
    crate::tabs::TABS[tab].pages()[local].name
}

pub fn page_def(page: usize) -> Option<crate::core::tab::PageDef> {
    if page == HOME_PAGE {
        return None;
    }
    let (tab, local) = crate::tabs::resolve_page(page)?;
    Some(crate::tabs::TABS[tab].pages()[local])
}

pub fn full_entries(m: &Menu) -> Vec<Entry> {
    m.entries()
}

/// Maximum number of entries (headers + rows) any `shown`-row window can contain.
/// Since headers and rows share the same slot height, this is the page's fixed
/// viewport capacity, independent of the current scroll position.
pub(crate) fn window_capacity(full: &[Entry], count: usize, shown: usize) -> usize {
    if count == 0 || shown == 0 || full.is_empty() {
        return 0;
    }
    if full.iter().all(|e| matches!(e, Entry::Row(_))) {
        return full.len().min(count).min(shown);
    }
    let mut row_pos = vec![usize::MAX; count];
    for (i, e) in full.iter().enumerate() {
        if let Entry::Row(r) = *e
            && r < count
        {
            row_pos[r] = i;
        }
    }
    let mut max = 0usize;
    for top in 0..count {
        let pos = row_pos[top];
        if pos == usize::MAX {
            continue;
        }
        let start = if top == 0 {
            0
        } else if row_pos[top - 1] != usize::MAX {
            row_pos[top - 1] + 1
        } else {
            let mut s = pos;
            while s > 0 && matches!(full[s - 1], Entry::Header(_)) {
                s -= 1;
            }
            s
        };
        let last = top + shown - 1;
        let end = if last < count && row_pos[last] != usize::MAX {
            row_pos[last] + 1
        } else {
            full.len()
        };
        max = max.max(end.saturating_sub(start));
    }
    max
}

/// Slice of the page entries currently visible at `m.top`, plus the entry
/// offsets and fixed capacity used for scrollbar placement. Long pages always
/// return exactly `capacity` entries so the panel body is fully filled; near
/// the end the window reaches back to keep the last rows flush with the footer.
pub struct PageWindow {
    pub start: usize,
    pub total: usize,
    pub capacity: usize,
    pub entries: Vec<Entry>,
}
pub fn visible_window(m: &Menu) -> PageWindow {
    let full = full_entries(m);
    let total = full.len();
    let count = m.count();
    let shown = page_rows(m);
    if full.is_empty() || count == 0 || shown == 0 {
        return PageWindow {
            start: 0,
            total,
            capacity: 0,
            entries: Vec::new(),
        };
    }
    let capacity = window_capacity(&full, count, shown);
    let top = m.top.min(count - 1);
    let Some(pos_top) = full
        .iter()
        .position(|e| matches!(e, Entry::Row(r) if *r == top))
    else {
        return PageWindow {
            start: 0,
            total,
            capacity,
            entries: Vec::new(),
        };
    };
    let mut start = pos_top;
    while start > 0 && matches!(full[start - 1], Entry::Header(_)) {
        start -= 1;
    }
    let last_wanted = top + shown - 1;
    let mut end = if last_wanted < count {
        full.iter()
            .position(|e| matches!(e, Entry::Row(r) if *r == last_wanted))
            .map_or(total, |p| p + 1)
    } else {
        total
    };
    if end <= start {
        end = total;
    }
    while end - start < capacity && end < total {
        end += 1;
    }
    while end - start < capacity && start > 0 {
        start -= 1;
    }
    PageWindow {
        start,
        total,
        capacity,
        entries: full[start..end].to_vec(),
    }
}

pub fn visible_entries(m: &Menu) -> Vec<Entry> {
    visible_window(m).entries
}

pub fn visible_height(m: &Menu) -> f32 {
    visible_entries(m)
        .into_iter()
        .map(|e| match e {
            Entry::Header(_) => HEADER_H,
            Entry::Row(_) => crate::ui::ROW,
        })
        .sum::<f32>()
}
