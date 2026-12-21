//! Persistent weapon builds. The global options INI never owns this data.
use super::WEAPONS;
use super::attachments::build::Build;
use std::{io, path::PathBuf};

pub const CAP: usize = 200;
pub const MAX_NAME: usize = 32;
const SECTION: &str = "[WeaponPresets]";

#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    pub id: u32,
    pub name: String,
    pub build: Build,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Library(pub Vec<Preset>);

fn path() -> io::Result<PathBuf> {
    crate::DIR
        .get()
        .map(|dir| dir.join("weapon_presets.ini"))
        .ok_or_else(|| io::Error::other("missing mod directory"))
}

pub fn clean(text: &str) -> Option<String> {
    let s: String = text
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '|' | '=' | '[' | ']'))
        .take(MAX_NAME)
        .collect();
    let name = s.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

fn decode(line: &str) -> Option<(Preset, usize)> {
    let (id, values) = line.split_once('=')?;
    let id = id.parse::<u32>().ok().filter(|&n| n > 0)?;
    let mut fields = values.split('|');
    let hash = u32::from_str_radix(fields.next()?, 16).ok()?;
    WEAPONS.iter().find(|w| w.hash == hash)?;
    let finish = match fields.next()? {
        "-" => None,
        s => Some(s.parse().ok()?),
    };
    let raw = fields.next()?;
    let parts = if raw.is_empty() {
        vec![]
    } else {
        raw.split(',')
            .map(|s| u32::from_str_radix(s, 16))
            .collect::<Result<Vec<_>, _>>()
            .ok()?
    };
    let name = clean(fields.next()?)?;
    if fields.next().is_some() || parts.len() > 64 {
        return None;
    }
    let (build, filtered) = Build::from_parts(hash, &parts, finish);
    Some((Preset { id, name, build }, filtered))
}

impl Library {
    pub fn parse(text: &str) -> (Self, usize) {
        let mut out = Self::default();
        let mut ignored = 0;
        let mut section = false;
        for line in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
            if line.starts_with('[') {
                section = line == SECTION;
                continue;
            }
            if !section || line.is_empty() || line.starts_with([';', '#']) {
                continue;
            }
            if out.0.len() < CAP
                && line.len() <= 1024
                && let Some((preset, bad)) = decode(line)
                && out.get(preset.id).is_none()
            {
                ignored += bad;
                out.0.push(preset);
            } else {
                ignored += 1;
            }
        }
        (out, ignored)
    }
    fn text(&self) -> String {
        let mut text = format!("{SECTION}\n");
        for p in &self.0 {
            let parts = p
                .build
                .parts()
                .iter()
                .map(|h| format!("{h:08X}"))
                .collect::<Vec<_>>()
                .join(",");
            let finish = p.build.finish.map_or("-".to_owned(), |i| i.to_string());
            text.push_str(&format!(
                "{}={:08X}|{finish}|{parts}|{}\n",
                p.id, p.build.view.hash, p.name
            ));
        }
        text
    }
    pub fn load() -> io::Result<Self> {
        match std::fs::read_to_string(path()?) {
            Ok(raw) => {
                let (library, ignored) = Self::parse(&raw);
                crate::log(format!(
                    "weapons: action=preset_load count={} ignored={ignored}",
                    library.0.len()
                ));
                Ok(library)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e),
        }
    }
    pub fn save(&self) -> io::Result<()> {
        self.write_to(&path()?)
    }

    fn write_to(&self, dest: &std::path::Path) -> io::Result<()> {
        let text = self.text();
        if Self::parse(&text) != (self.clone(), 0) {
            return Err(io::Error::other("invalid preset data"));
        }
        crate::core::ini::write_atomic(dest, &text)
    }
    pub fn get(&self, id: u32) -> Option<&Preset> {
        self.0.iter().find(|p| p.id == id)
    }
    pub fn add(&mut self, raw: &str, build: Build) -> Option<u32> {
        if self.0.len() >= CAP {
            return None;
        }
        let id = self
            .0
            .iter()
            .map(|p| p.id)
            .max()
            .unwrap_or(0)
            .checked_add(1)
            .or_else(|| (1..=CAP as u32).find(|&id| self.get(id).is_none()))?;
        self.0.push(Preset {
            id,
            name: clean(raw)?,
            build,
        });
        Some(id)
    }
    pub fn rename(&mut self, id: u32, raw: &str) -> Option<u32> {
        self.0.iter_mut().find(|p| p.id == id)?.name = clean(raw)?;
        Some(id)
    }
    pub fn update(&mut self, id: u32, build: Build) -> Option<u32> {
        let p = self
            .0
            .iter_mut()
            .find(|p| p.id == id && p.build.view.hash == build.view.hash)?;
        p.build = build;
        Some(id)
    }
    pub fn remove(&mut self, id: u32) -> Option<u32> {
        let index = self.0.iter().position(|p| p.id == id)?;
        self.0.remove(index);
        Some(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip_unicode_update_rename_and_delete() {
        let mut l = Library::default();
        let mut draft = Build::stock(0x298d4e30);
        let id = l.add("  A|[β]  ", draft).unwrap();
        assert_eq!(l.get(id).unwrap().name, "Aβ");
        draft.change(super::super::Attach::Kit);
        draft.finish = Some(3);
        assert!(l.update(id, draft).is_some());
        assert_eq!(l.rename(id, "  "), None);
        assert_eq!(l.rename(id, "Nacht"), Some(id));
        assert_eq!(Library::parse(&l.text()), (l.clone(), 0));
        assert_eq!(l.remove(id), Some(id));
        assert_eq!(l.remove(id), None);
        assert!(l.0.is_empty());
    }
    #[test]
    fn atomic_replace_preserves_previous_file_on_invalid_build() {
        let target = std::env::temp_dir().join(format!("weapon-store-{}.ini", std::process::id()));
        let mut l = Library::default();
        l.add("Test", Build::stock(0x298d4e30)).unwrap();
        l.write_to(&target).unwrap();
        l.rename(1, "New");
        l.write_to(&target).unwrap();
        let good = std::fs::read_to_string(&target).unwrap();
        assert_eq!(Library::parse(&good).0, l);
        l.0[0].build.view.hash = 0;
        assert!(l.write_to(&target).is_err());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), good);
        std::fs::remove_file(target).unwrap();
    }
    #[test]
    fn corrupt_duplicates_unknown_parts_and_cap() {
        let (l, bad) = Library::parse(
            "[WeaponPresets]\n1=298D4E30|99|FFFFFFFF|ok\n1=298D4E30|-||dup\n2=0|-||bad\nbroken\n0=298D4E30|-||zero",
        );
        assert_eq!((l.0.len(), bad), (1, 6));
        assert!(l.0[0].build.parts().is_empty());
        let mut s = format!("{SECTION}\n");
        for id in 1..=CAP + 1 {
            s += &format!("{id}=298D4E30|-||ok\n");
        }
        let (mut l, bad) = Library::parse(&s);
        assert_eq!((l.0.len(), bad), (CAP, 1));
        assert_eq!(l.add("overflow", Build::stock(0x298d4e30)), None);
    }
}
