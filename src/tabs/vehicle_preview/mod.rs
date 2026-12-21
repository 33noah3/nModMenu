//! Vehicle Preview feature tab (behind feature `vehpreview`). The 3D preview
//! service lives in `crate::vehicle_preview`; this tab only exposes the page
//! and waits for its key/overlay hooks.

use crate::core::tab::{Entry, HomeEntry, HomeStyle, PageDef, Parent, RowView, Shot, Tab, Widget};
use crate::menu::{Menu, HOME_PAGE};

pub const PAGE_COUNT: usize = 1;
pub const LOCAL_PAGE: usize = 0;
pub const VEH_PREVIEW_PAGE: usize = crate::tabs::VEHICLE_PREVIEW_BASE;
pub const ROW_COUNT: usize = 0;

const PAGES: &[PageDef] = &[PageDef::new(
    "Vehicle Preview",
    "MODS / VEHICLE PREVIEW",
    false,
)];

#[derive(Clone, PartialEq, Default, Debug)]
pub struct State {
    pub enabled: bool,
}
pub static TAB: VehiclePreviewTab = VehiclePreviewTab;
pub struct VehiclePreviewTab;

impl Menu {
    pub fn init_veh_preview(&mut self) {
        self.tabs.vehicle_preview.enabled = true;
    }
    pub fn has_veh_preview(&self) -> bool {
        self.tabs.vehicle_preview.enabled
    }
    pub fn veh_preview_home_row(&self) -> Option<usize> {
        if !self.tabs.vehicle_preview.enabled {
            return None;
        }
        let off = usize::from(self.home_banner().is_some());
        self.home_entries()
            .iter()
            .position(|(t, _)| crate::tabs::TABS[*t].id() == "vehicle_preview")
            .map(|row| row + off)
    }
    pub fn preview_selection(&self) -> Option<u64> {
        if let Some(row) = self.source_row(VEH_PREVIEW_PAGE) {
            crate::vehicle_preview::TEST_VEHICLES
                .get(row)
                .map(|&(_, name)| crate::vehicle_preview::model_hash(name))
        } else {
            None
        }
    }
}

impl Tab for VehiclePreviewTab {
    fn id(&self) -> &'static str {
        "vehicle_preview"
    }
    fn pages(&self) -> &'static [PageDef] {
        PAGES
    }
    fn home(&self) -> Option<HomeEntry> {
        Some(HomeEntry {
            label: "Vehicle Preview",
            target_page: LOCAL_PAGE,
            style: HomeStyle::Normal,
            favoritable: true,
        })
    }
    fn home_active(&self, m: &Menu) -> bool {
        m.tabs.vehicle_preview.enabled
    }
    fn count(&self, _m: &Menu, _page: usize) -> usize {
        crate::vehicle_preview::TEST_VEHICLES.len()
    }
    fn entries(&self, m: &Menu, page: usize) -> Vec<Entry> {
        (0..self.count(m, page)).map(Entry::Row).collect()
    }
    fn row_view(&self, _m: &Menu, _page: usize, row: usize) -> RowView {
        let label = crate::vehicle_preview::TEST_VEHICLES
            .get(row)
            .map(|&(_, name)| name)
            .unwrap_or("");
        RowView::new(label, Widget::Plain, true)
    }
    fn parent(&self, _m: &Menu, _page: usize) -> Parent {
        Parent::Home
    }
    fn init_menu(&self, m: &mut Menu) {
        m.init_veh_preview();
    }
    fn after_key(&self, m: &Menu, _key: u32, closed: bool) {
        // Vehicles handles focus changes outside this page, including Favorites.
        if !closed && m.source_row(VEH_PREVIEW_PAGE).is_none() {
            return;
        }
        if closed {
            crate::vehicle_preview::hide();
        } else {
            match m.preview_selection() {
                Some(model) => crate::vehicle_preview::show(model),
                None => crate::vehicle_preview::hide(),
            }
        }
    }
    fn on_overlay_closed(&self) {
        crate::vehicle_preview::hide();
    }
    fn init_fiber(
        &self,
        vh: windows::Win32::Foundation::HMODULE,
        _base: usize,
        _image_size: usize,
    ) {
        unsafe {
            crate::vehicle_preview::init(vh);
        }
    }
    fn tick(&self, _base: usize) {
        unsafe {
            crate::vehicle_preview::tick();
        }
    }
    fn shots(&self) -> Vec<Shot> {
        vec![Shot {
            name: "vehicle-preview",
            setup: |m| {
                m.page = VEH_PREVIEW_PAGE;
                m.init_veh_preview();
                m.row = 1;
            },
        }]
    }
}

/// Kept for parity with old core; the page is always reachable through Home
/// only while the feature is enabled.
pub const _HOME_PAGE: usize = HOME_PAGE;
