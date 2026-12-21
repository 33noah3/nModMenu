//! Tab plugin contract. Core only talks to tabs through this trait and the
//! registry list in `crate::tabs`.

pub use crate::menu::Entry;
use crate::menu::{Fav, Menu};
use std::path::Path;
use windows::Win32::Foundation::HMODULE;

#[derive(Clone, Copy, Debug)]
pub struct PageDef {
    pub name: &'static str,
    pub heading: &'static str,
    pub open_footer: bool,
}

impl PageDef {
    pub const fn new(name: &'static str, heading: &'static str, open_footer: bool) -> Self {
        Self {
            name,
            heading,
            open_footer,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HomeStyle {
    Normal,
    FavoritesStar,
    NoStarLink,
    Search,
}

/// Which Home section a tab's entries are listed in (BROWSE list or the MENU area at the bottom).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HomeGroup {
    Browse,
    Menu,
}

#[derive(Clone, Copy, Debug)]
pub struct HomeEntry {
    pub label: &'static str,
    /// Local page id inside the declaring tab.
    pub target_page: usize,
    pub style: HomeStyle,
    pub favoritable: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Widget {
    Link,
    LinkNoStar,
    HomeSearch,
    Plain,
    EmptyHint,
    HomeFavorites { count: usize },
    /// Top-of-Home update banner: right-aligned available version/tag.
    HomeUpdate { version: String },
    Switch { on: bool },
    Slider { fraction: f32, text: String, show_handle: bool },
    Action { verb: &'static str },
    Choice { text: String },
    Setting { text: String, capturing: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub struct RowView {
    pub label: String,
    pub widget: Widget,
    pub available: bool,
    /// Read-only value/status row (still drawn with its widget, never cued as an action).
    pub read_only: bool,
    /// Optional disambiguating translation key when the same English source
    /// label means different things in different tabs (e.g. Muscle).
    pub i18n_key: Option<&'static str>,
}

impl RowView {
    pub fn new(label: impl Into<String>, widget: Widget, available: bool) -> Self {
        Self {
            label: label.into(),
            widget,
            available,
            read_only: false,
            i18n_key: None,
        }
    }

    pub fn with_i18n_key(mut self, key: &'static str) -> Self {
        self.i18n_key = Some(key);
        self
    }

    /// Marks a read-only info/status row: it keeps its widget for drawing,
    /// but ENTER/LEFT/RIGHT never produce an activation cue.
    pub fn read_only(mut self) -> Self {
        self.read_only = true;
        self
    }
}

/// Result of decoding a `page:` favorite token: either a local page of the
/// tab, or (for legacy tokens such as `page:LongGuns`) a global row id.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DecodedFav {
    Page(usize),
    Row(usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Parent {
    Home,
    Local { page: usize, row: usize },
}

pub struct Shot {
    pub name: &'static str,
    pub setup: fn(&mut Menu),
}

/// A full-frame preview image (e.g. a mock ESP overlay frame) rendered directly
/// to `<name>-bright.png` / `<name>-dark.png` by `preview --shots`.
pub struct FrameShot {
    pub name: &'static str,
    pub width: u32,
    pub height: u32,
    /// Builds the layers for this frame; `dark` selects the dark backdrop variant.
    pub build: fn(u32, u32, bool) -> Vec<crate::core::ui::Layer>,
}

/// Optional thumbnail preview card shown above the list for the focused item.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PreviewCard {
    /// None keeps the picture frame and shows the placeholder.
    pub image_key: Option<u64>,
    pub model_name: &'static str,
    pub title: &'static str,
    pub subtitle: &'static str,
    /// What Enter does on this row, shown next to the key cap (e.g. "SPAWN").
    pub action: &'static str,
}

/// One icon badge in a build/loadout preview strip.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PreviewBadge {
    /// Decoded-cache key for an optional alpha icon (registered via `thumbs::cache::set_override`).
    pub icon_key: Option<u64>,
    /// Short 2-3 char fallback glyph if the icon pak is absent.
    pub fallback: &'static str,
    /// True when a custom (non-stock) item is fitted in this slot.
    pub active: bool,
    /// True when the user is currently editing this slot.
    pub focused: bool,
}

/// One slot summary line in a build/loadout preview legend.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PreviewSlot {
    pub slot: String,
    pub value: String,
    /// True when a custom (non-empty/non-stock) item is fitted.
    pub fitted: bool,
    /// True when this slot is currently being edited.
    pub focused: bool,
}

/// One editable slot with native coordinates on the transparent weapon image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mount {
    pub row: usize,
    // Pixel centers in the original 256- or 512-wide PNG, before display scaling.
    pub x: u16,
    pub y: u16,
    pub top: bool,
    pub icon: Option<u64>,
    pub label: String,
    pub active: bool,
    pub focus: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageStat {
    pub label: String,
    pub value: String,
    pub meter: Option<StageMeter>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageMeter {
    pub current: usize,
    pub maximum: usize,
    pub stock: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageMod {
    pub icon: Option<u64>,
    pub label: String,
    pub active: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildStage {
    pub editing_parts: bool,
    pub custom_finish: bool,
    pub square: bool,
    pub mounts: Vec<Mount>,
    pub count: usize,
    pub caption: String,
    pub value: String,
    /// Real weapon metadata rows shown in the right info panel (already source keys/values).
    pub stats: Vec<StageStat>,
    /// Fitted/available attachment icons for the MODS row (attachments.pak cache keys).
    pub mods: Vec<StageMod>,
}

/// Rich preview panel (thumbnail + icon badges + slot legend) shown above the list.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct BuildPreview {
    pub stage: Option<BuildStage>,
    pub image_key: Option<u64>,
    pub model_name: &'static str,
    pub title: &'static str,
    pub subtitle: String,
    pub badges: Vec<PreviewBadge>,
    pub slots: Vec<PreviewSlot>,
    /// Optional overflow summary (e.g. "+3 more fitted") when more slots are active than shown.
    pub overflow: Option<String>,
}

pub trait Tab: Sync {
    fn id(&self) -> &'static str;
    fn pages(&self) -> &'static [PageDef];
    /// Reserved placeholder page slot kept only for stable page IDs; it must not
    /// be reachable from menus, search, counts or parent navigation.
    fn hidden_page(&self, _local: usize) -> bool {
        false
    }
    fn home(&self) -> Option<HomeEntry> {
        None
    }
    fn home_group(&self) -> HomeGroup {
        HomeGroup::Browse
    }
    /// A second Home row for another local page of the same tab.
    fn home_extra(&self) -> Option<HomeEntry> {
        None
    }
    /// Name that identifies a page in `section:` favorite tokens; keep it stable across label renames.
    fn page_key_name(&self, local: usize) -> &'static str {
        self.pages()[local].name
    }
    /// Resolves a legacy `section:` page key (e.g. `sandbox.<hash>` from a renamed page)
    /// to a current local page index. Used only when no current page key matches.
    fn decode_section_key(&self, _key: &str) -> Option<usize> {
        None
    }
    /// Search and Favorites project other tabs' identities and must not index themselves.
    fn bind_list(&self, _m: &Menu) -> bool { false }
    fn projection(&self) -> bool { false }
    fn text_input(&self) -> bool { false }
    fn typing(&self, _m: &Menu) -> bool { self.text_input() }
    fn type_key(&self, _m: &mut Menu, _key: u32) -> bool { false }
    fn subtitle<'a>(&self, _m: &'a Menu, _row: usize) -> Option<&'a str> { None }
    fn home_active(&self, _m: &Menu) -> bool {
        true
    }
    fn home_status(&self, _m: &Menu) -> Option<bool> {
        None
    }

    fn count(&self, _m: &Menu, _page: usize) -> usize {
        0
    }
    fn entries(&self, m: &Menu, page: usize) -> Vec<Entry> {
        (0..self.count(m, page)).map(Entry::Row).collect()
    }
    fn row_view(&self, m: &Menu, page: usize, row: usize) -> RowView;
    fn row_view_by_id(&self, _m: &Menu, _row_id: usize) -> Option<RowView> {
        None
    }
    fn index(&self, _m: &Menu, _page: usize, _row: usize) -> usize {
        0
    }
    /// Global row id of the focused selectable row, when it maps to a row of
    /// this tab (used by sound cues and favorites).
    fn current_row_id(&self, m: &Menu, page: usize, row: usize) -> Option<usize> {
        let id = self.index(m, page, row);
        self.owns_row(id).then_some(id)
    }
    /// Optional explicit identity. Return a page link or an owned row with a
    /// working codec. None automatically uses the page and stable row label.
    fn fav_target(&self, _m: &Menu, _page: usize, _row: usize) -> Option<Fav> {
        None
    }
    /// False for rows that must not get a favourite star (fixed or one-shot rows).
    fn favoritable(&self, _m: &Menu, _page: usize, _row: usize) -> bool {
        true
    }
    fn owns_row(&self, _row_id: usize) -> bool {
        false
    }
    fn value_at(&self, _m: &Menu, _row_id: usize) -> Option<f64> {
        None
    }
    fn row_label(&self, _row_id: usize) -> Option<&'static str> {
        None
    }
    fn is_action(&self, _m: &Menu, _row_id: usize) -> bool {
        false
    }
    fn interact_row(&self, _m: &mut Menu, _row_id: usize, _key: u32) {}
    /// Invoked when a keyboard or controller keybind fires on an owned row.
    /// `source` is `"key"` or `"pad"`. Defaults to `interact_row`.
    fn interact_bound_row(&self, m: &mut Menu, row_id: usize, key: u32, _source: &'static str) {
        self.interact_row(m, row_id, key);
    }

    /// LEFT/RIGHT/ENTER on one of this tab's pages. `tab` is the tab's index in
    /// the registry, `page` is local.
    fn press(&self, _m: &mut Menu, _tab: usize, _page: usize, _key: u32) {}
    /// Optional tab-specific UP/DOWN handling before generic row wrapping.
    /// Return true when the key was consumed.
    fn navigate(&self, _m: &mut Menu, _page: usize, _key: u32) -> bool {
        false
    }
    /// Called after Back navigation lands on one of this tab's pages.
    fn on_back(&self, _m: &mut Menu) {}
    fn parent(&self, _m: &Menu, _page: usize) -> Parent {
        Parent::Home
    }

    fn encode_page(&self, _local: usize) -> Option<&'static str> {
        None
    }
    fn decode_page(&self, _token: &str) -> Option<DecodedFav> {
        None
    }
    fn encode_row(&self, _row_id: usize) -> Option<String> {
        None
    }
    fn decode_row(&self, _owner: &str, _key: &str) -> Option<usize> {
        None
    }
    fn favorite_row_ids(&self) -> Vec<usize> {
        Vec::new()
    }

    fn init_menu(&self, _m: &mut Menu) {}
    fn refresh(&self, _m: &mut Menu) {}
    /// Put every persisted value of this tab back to its default and push it to the
    /// game through the same setters a user toggle uses. Never run one-shot actions.
    /// Called by Settings > Reset to Defaults; the ini is rewritten by the caller.
    fn reset_defaults(&self, _m: &mut Menu) {}
    fn changed(&self, _before: &Menu, _after: &Menu) -> bool {
        false
    }
    fn load(&self, _m: &mut Menu, _path: &Path) {}
    fn save(&self, _m: &Menu, _s: &mut String) {}
    fn dirty(&self, _m: &Menu) -> bool {
        false
    }
    /// Hash of this tab's dirty state used by the save timer to notice changes
    /// (matches the old per-flag comparison).
    fn dirty_state(&self, m: &Menu) -> u64 {
        self.dirty(m) as u64
    }
    fn clear_dirty(&self, _m: &mut Menu) {}
    fn load_priority(&self) -> u8 {
        100
    }
    /// True for tabs that load menu settings or user data (Settings, Favorites,
    /// saved Teleport locations) which stay restored even when Settings >
    /// Remember Options is OFF. Feature tabs keep the default `false`.
    fn always_load(&self) -> bool {
        false
    }
    fn save_priority(&self) -> u8 {
        100
    }

    fn poll_session(&self, _m: &mut Menu) {}
    fn poll_idle(&self) {}
    fn on_open(&self, _m: &mut Menu) {}
    fn after_key(&self, _m: &Menu, _key: u32, _closed: bool) {}
    fn on_overlay_closed(&self) {}
    fn on_session_end(&self) {}
    fn capture_key(&self, _m: &mut Menu, _vk: u32) -> Option<bool> {
        None
    }

    fn init_fiber(&self, _vh: HMODULE, _base: usize, _image_size: usize) {}
    fn tick(&self, _base: usize) {}
    /// True while this tab needs a full-client overlay drawn over the game (menu open or closed).
    fn overlay_active(&self, _m: &Menu) -> bool {
        false
    }
    /// True when the shared ViceHook server fiber should be started even
    /// before the menu has been opened (e.g. a persisted overlay or its hotkey).
    fn needs_fiber(&self, _m: &Menu) -> bool {
        false
    }
    /// Optional full-client dynamic overlay layer for the current frame.
    fn overlay_layer(&self, _m: &Menu, _w: f32, _h: f32) -> Option<crate::core::ui::Layer> {
        None
    }
    fn sound_played(
        &self,
        _meta: u32,
        _sound: u32,
        _set: u32,
        _flag: u32,
        _q_before: u32,
        _q_after: u32,
    ) {
    }
    fn shots(&self) -> Vec<Shot> {
        Vec::new()
    }
    fn frame_shots(&self) -> Vec<FrameShot> {
        Vec::new()
    }
    fn preview_card(&self, _m: &Menu) -> Option<PreviewCard> {
        None
    }
    fn build_preview(&self, _m: &Menu) -> Option<BuildPreview> {
        None
    }
}
