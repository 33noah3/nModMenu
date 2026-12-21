//! Preset locations converted from GTA VI Landmarks Data by gtadb.org and
//! contributors (https://map.gtadb.org), CC BY 4.0. See locations.tsv header.
//! Positions are community-placed and approximate; z is always 0 in this
//! dataset and asks the teleport job to probe the ground before placing.
use crate::core::tab::PageDef;
use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

const DATA: &str = include_str!("locations.tsv");

pub const TELEPORT_PAGE: usize = 0;
pub const LOCATIONS_PAGE: usize = 1;
pub const REGION_BASE: usize = 2;
pub const REGION_COUNT: usize = 5;
pub const CATEGORY_PAGE_COUNT: usize = 54;
pub const CATEGORY_BASE: usize = REGION_BASE + REGION_COUNT;
pub const TOTAL_PAGES: usize = CATEGORY_BASE + CATEGORY_PAGE_COUNT;
/// Preset row ids live above the saved-location range (100_004..=1_100_003).
pub const PRESET_BASE: usize = 2_000_000;

#[derive(Debug)]
pub struct Place {
    pub id: &'static str,
    pub pos: [f32; 3],
    pub region: &'static str,
    pub district: &'static str,
    pub category: &'static str,
    pub flags: &'static str,
    pub name: &'static str,
    /// Muted second line: district, followed by flags such as closed/unconfirmed.
    pub detail: String,
}

#[derive(Debug)]
pub struct CategoryGroup {
    pub name: &'static str,
    /// Local page id of this region+category listing.
    pub page: usize,
    /// Indices into `Catalog::places`, sorted by name.
    pub places: Vec<usize>,
}

#[derive(Debug)]
pub struct RegionGroup {
    pub name: &'static str,
    /// Local page id listing this region's categories.
    pub page: usize,
    pub categories: Vec<CategoryGroup>,
}

#[derive(Debug)]
pub struct Catalog {
    pub places: Vec<Place>,
    pub regions: Vec<RegionGroup>,
    pages: Vec<PageDef>,
    page_keys: Vec<String>,
    /// Per category page (index = local page - CATEGORY_BASE): region and category.
    category_pages: Vec<(usize, usize)>,
    by_id: HashMap<&'static str, usize>,
}

static CATALOG: LazyLock<Catalog> = LazyLock::new(|| Catalog::build(DATA).expect("locations.tsv"));

pub fn catalog() -> &'static Catalog {
    &CATALOG
}

pub fn pages() -> &'static [PageDef] {
    &catalog().pages
}

pub fn regions() -> &'static [RegionGroup] {
    &catalog().regions
}

pub fn page_key(local: usize) -> Option<&'static str> {
    catalog().page_keys.get(local).map(String::as_str)
}

pub fn find_page_key(key: &str) -> Option<usize> {
    catalog().page_keys.iter().position(|k| k == key)
}

pub fn region_page(region: usize) -> Option<usize> {
    regions().get(region).map(|r| r.page)
}

/// Local page for a region's category row, or None when out of range.
pub fn category_page(region: usize, category: usize) -> Option<usize> {
    regions()
        .get(region)?
        .categories
        .get(category)
        .map(|c| c.page)
}

/// Inverse of `category_page` for a category listing page.
pub fn category_page_info(page: usize) -> Option<(usize, usize)> {
    catalog().category_pages.get(page.checked_sub(CATEGORY_BASE)?).copied()
}

pub fn row_id(place_index: usize) -> usize {
    PRESET_BASE + place_index
}

pub fn place_by_row(row_id: usize) -> Option<&'static Place> {
    let index = row_id.checked_sub(PRESET_BASE)?;
    catalog().places.get(index)
}

pub fn place_by_id(id: &str) -> Option<&'static Place> {
    let index = *catalog().by_id.get(id)?;
    catalog().places.get(index)
}

pub fn row_id_by_id(id: &str) -> Option<usize> {
    catalog().by_id.get(id).map(|&index| row_id(index))
}

pub fn page_len(page: usize) -> usize {
    category_page_info(page).map_or(0, |(ri, ci)| {
        catalog().regions[ri].categories[ci].places.len()
    })
}

pub fn row_id_at(page: usize, row: usize) -> Option<usize> {
    let (ri, ci) = category_page_info(page)?;
    let catalog = catalog();
    let place_index = *catalog.regions.get(ri)?.categories.get(ci)?.places.get(row)?;
    Some(row_id(place_index))
}

/// Place at a category-page row, in sorted display order.
pub fn place_for_row(page: usize, row: usize) -> Option<&'static Place> {
    let (ri, ci) = category_page_info(page)?;
    let catalog = catalog();
    let place_index = *catalog.regions.get(ri)?.categories.get(ci)?.places.get(row)?;
    catalog.places.get(place_index)
}

pub fn search(query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let places = &catalog().places;
    let mut ranked = Vec::new();
    for (i, place) in places.iter().enumerate() {
        let name = place.name.to_lowercase();
        let district = place.district.to_lowercase();
        let rank = if name.starts_with(&q) {
            0
        } else if name.split_whitespace().any(|w| w.starts_with(&q)) {
            1
        } else if name.contains(&q) {
            2
        } else if district.contains(&q) {
            3
        } else {
            continue;
        };
        ranked.push((rank, name, i));
    }
    ranked.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)).then_with(|| places[a.2].id.cmp(places[b.2].id)));
    ranked.into_iter().map(|(_, _, i)| i).collect()
}

fn parse(text: &'static str) -> Result<Vec<Place>, String> {
    let mut places = Vec::new();
    let mut ids = HashMap::new();
    for (line_no, line) in text.lines().enumerate() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let f: Vec<&'static str> = line.split('\t').collect();
        if f.len() != 9 {
            return Err(format!("line {}: expected 9 columns, got {}", line_no + 1, f.len()));
        }
        let number = |idx: usize| -> Result<f32, String> {
            f[idx]
                .parse::<f32>()
                .ok()
                .filter(|v| v.is_finite())
                .ok_or_else(|| format!("line {}: bad number {:?}", line_no + 1, f[idx]))
        };
        let pos = [number(1)?, number(2)?, number(3)?];
        if ids.insert(f[0], places.len()).is_some() {
            return Err(format!("line {}: duplicate id {}", line_no + 1, f[0]));
        }
        let (district, flags) = (f[5], f[7]);
        let detail = if flags.is_empty() {
            district.to_string()
        } else {
            format!("{district} - {}", flags.replace(',', ", "))
        };
        places.push(Place {
            id: f[0],
            pos,
            region: f[4],
            district,
            category: f[6],
            flags,
            name: f[8],
            detail,
        });
    }
    Ok(places)
}

impl Catalog {
    fn build(text: &'static str) -> Result<Self, String> {
        let places = parse(text)?;
        let mut by_id = HashMap::new();
        let mut tree: BTreeMap<&'static str, BTreeMap<&'static str, Vec<usize>>> = BTreeMap::new();
        for (index, place) in places.iter().enumerate() {
            by_id.insert(place.id, index);
            tree.entry(place.region)
                .or_default()
                .entry(place.category)
                .or_default()
                .push(index);
        }
        let mut regions: Vec<RegionGroup> = tree
            .into_iter()
            .enumerate()
            .map(|(ri, (name, categories))| RegionGroup {
                name,
                page: REGION_BASE + ri,
                categories: categories
                    .into_iter()
                    .map(|(name, mut indices)| {
                        indices.sort_by(|&a, &b| {
                            places[a]
                                .name
                                .to_lowercase()
                                .cmp(&places[b].name.to_lowercase())
                                .then_with(|| places[a].id.cmp(places[b].id))
                        });
                        CategoryGroup {
                            name,
                            page: 0,
                            places: indices,
                        }
                    })
                    .collect(),
            })
            .collect();
        if regions.len() != REGION_COUNT {
            return Err(format!("expected {REGION_COUNT} regions, got {}", regions.len()));
        }
        let mut pages = vec![
            PageDef::new("Teleport", "MODS / TELEPORT", false),
            PageDef::new("Locations", "TELEPORT / LOCATIONS", false),
        ];
        let mut page_keys = vec!["Teleport".to_string(), "Locations".to_string()];
        for region in &regions {
            pages.push(PageDef::new(region.name, region.name, false));
            page_keys.push(format!("Locations/{}", region.name));
        }
        let mut category_pages = Vec::new();
        for (ri, region) in regions.iter_mut().enumerate() {
            for (ci, category) in region.categories.iter_mut().enumerate() {
                category.page = pages.len();
                pages.push(PageDef::new(category.name, category.name, false));
                page_keys.push(format!("Locations/{}/{}", region.name, category.name));
                category_pages.push((ri, ci));
            }
        }
        if category_pages.len() != CATEGORY_PAGE_COUNT || pages.len() != TOTAL_PAGES {
            return Err(format!(
                "page table mismatch: {} categories, {} pages",
                category_pages.len(),
                pages.len()
            ));
        }
        Ok(Self {
            places,
            regions,
            pages,
            page_keys,
            category_pages,
            by_id,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_rows_with_unique_ids_and_finite_coords() {
        let places = parse(DATA).unwrap();
        assert_eq!(places.len(), 1414);
        let mut ids = std::collections::HashSet::new();
        for place in &places {
            assert!(ids.insert(place.id), "duplicate id {}", place.id);
            assert!(place.pos.iter().all(|v| v.is_finite()), "{}", place.id);
            assert!(super::super::game::valid(place.pos), "{}", place.id);
            assert!(!place.name.is_empty(), "{}", place.id);
            assert!(!place.region.is_empty() && !place.category.is_empty());
        }
        assert_eq!(ids.len(), 1414);
        assert!(DATA.contains("source:") && DATA.contains("CC BY 4.0") && DATA.contains("changes: reformatted"));
        assert!(DATA.contains("https://map.gtadb.org"));
    }

    #[test]
    fn rejects_bad_rows() {
        assert!(parse("# header\nL1\t1\t2\tNaN\tR\tD\tC\t\tN\n").is_err());
        assert!(parse("L1\t1\t2\t0\tR\tD\tC\t\tN\nL1\t1\t2\t0\tR\tD\tC\t\tM\n").is_err());
        assert!(parse("L1\t1\t2\t0\tR\n").is_err());
    }

    #[test]
    fn regions_and_categories_group_every_place_once() {
        let c = catalog();
        assert_eq!(c.regions.len(), REGION_COUNT);
        let names: Vec<_> = c.regions.iter().map(|r| r.name).collect();
        assert_eq!(names, [
            "Counties & Wilderness",
            "Keys & Islands",
            "Towns",
            "Vice Beach",
            "Vice City",
        ]);
        let mut total = 0;
        for (ri, region) in c.regions.iter().enumerate() {
            assert_eq!(region.page, REGION_BASE + ri);
            assert!(!region.categories.is_empty());
            for (ci, category) in region.categories.iter().enumerate() {
                assert_eq!(category.page, category_page(ri, ci).unwrap());
                assert!(!category.places.is_empty());
                for (row, &index) in category.places.iter().enumerate() {
                    assert_eq!(c.places[index].region, region.name);
                    assert_eq!(c.places[index].category, category.name);
                    assert!(place_for_row(category.page, row).is_some());
                    total += 1;
                }
            }
        }
        assert_eq!(total, c.places.len());
        assert_eq!(c.pages.len(), TOTAL_PAGES);
        assert_eq!(pages().len(), TOTAL_PAGES);
        assert_eq!(c.by_id.len(), c.places.len());
    }

    #[test]
    fn page_keys_are_unique_and_roundtrip() {
        let c = catalog();
        let mut keys = std::collections::HashSet::new();
        for local in 0..TOTAL_PAGES {
            let key = page_key(local).unwrap();
            assert!(keys.insert(key), "duplicate page key {key}");
            assert_eq!(find_page_key(key), Some(local));
        }
        assert_eq!(c.pages.len(), TOTAL_PAGES);
    }

    #[test]
    fn search_matches_name_and_district() {
        let pizza = search("pizza");
        assert!(pizza.iter().any(|&i| catalog().places[i].name == "Pizza This"));
        let ocean = search("ocean beach");
        assert!(!ocean.is_empty());
        assert!(ocean.iter().any(|&i| {
            let p = &catalog().places[i];
            p.name.to_lowercase().contains("ocean beach") || p.district.to_lowercase().contains("ocean beach")
        }));
        assert!(search("  ").is_empty());
        let upper = search("PIZZA THIS");
        assert!(!upper.is_empty());
        assert_eq!(catalog().places[upper[0]].name, "Pizza This");
        let district = search("Tequesta Retreat");
        assert!(district.iter().any(|&i| catalog().places[i].district == "Tequesta Retreat"));
        assert!(search("no such location xyz").is_empty());
    }

    #[test]
    fn row_ids_roundtrip_for_every_place() {
        for (i, place) in catalog().places.iter().enumerate() {
            let id = row_id(i);
            assert_eq!(place_by_row(id).unwrap().id, place.id);
            assert_eq!(place_by_id(place.id).unwrap().id, place.id);
        }
        assert!(place_by_row(PRESET_BASE + catalog().places.len()).is_none());
        assert!(place_by_id("L1848").is_some());
        assert!(place_by_id("L1063-2").is_some());
    }

    #[test]
    fn flags_are_listed_in_muted_detail() {
        let p = place_by_id("L833").unwrap(); // Abandoned Observatory, unconfirmed
        assert_eq!(p.flags, "unconfirmed");
        assert_eq!(p.detail, "Kelly County - unconfirmed");
        let closed = catalog().places.iter().find(|p| p.flags.contains("closed")).unwrap();
        assert!(closed.detail.contains("closed"));
        let plain = place_by_id("L1542").unwrap();
        assert_eq!(plain.detail, plain.district);
    }
}
