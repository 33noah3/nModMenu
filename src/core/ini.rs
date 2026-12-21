use std::{
    fs,
    io::{self, Write},
    path::Path,
    sync::Mutex,
};

static INI_LOCK: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionSource {
    Existing,
    Imported,
    Defaulted,
    /// Remember Options is OFF: startup loaded the defaults instead of this section's values.
    RememberOff,
}

pub(crate) fn write_atomic_bytes(path: &Path, content: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension(format!("ini.{}.tmp", std::process::id()));
    let mut f = fs::File::create(&tmp)?;
    let result = (|| {
        f.write_all(content)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

pub(crate) fn write_atomic(path: &Path, content: &str) -> io::Result<()> {
    write_atomic_bytes(path, content.as_bytes())
}

/// Comment start (`;` or `#`) at line start or after whitespace. A `;` inside
/// a value such as `pad:LB+X;key:G` is not a comment.
fn comment_start(line: &str) -> usize {
    let bytes = line.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if (b == b';' || b == b'#') && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
            return i;
        }
    }
    line.len()
}

fn strip_comment(line: &str) -> &str {
    &line[..comment_start(line)]
}

pub fn patch(s: &mut String, section: &str, key: &str, v: &str) {
    let nl = if s.contains("\r\n") { "\r\n" } else { "\n" };
    let mut active = false;
    let mut pos = 0;
    let mut end = None;
    let mut found = None;
    for line in s.split_inclusive('\n') {
        let content = line.trim_end_matches(['\r', '\n']);
        let body = strip_comment(content).trim_start_matches('\u{feff}');
        let name = body.trim();
        if name.starts_with('[') {
            active = name.eq_ignore_ascii_case(&format!("[{section}]"))
        } else if active
            && let Some(eq) = body.find('=')
        {
            let k = body[..eq].trim();
            let value = &body[eq + 1..];
            if k.eq_ignore_ascii_case(key) {
                let lead = value.len() - value.trim_start_matches([' ', '\t']).len();
                let trimmed = value.trim();
                let start = pos + eq + 1 + lead;
                found = Some(start..start + trimmed.len());
            }
        }
        pos += line.len();
        if active {
            end = Some(pos)
        }
    }
    if let Some(r) = found {
        s.replace_range(r, v);
        return;
    }
    let p = end.unwrap_or(s.len());
    let prefix = if p == 0 || s[..p].ends_with('\n') || &s[..p] == "\u{feff}" {
        ""
    } else {
        nl
    };
    let head = if end.is_none() {
        format!("[{section}]{nl}")
    } else {
        String::new()
    };
    s.insert_str(p, &format!("{prefix}{head}{key} = {v}{nl}"))
}

/// Removes `key` from `section`, including its whole line. Missing entries are ignored.
pub fn remove(s: &mut String, section: &str, key: &str) {
    let mut active = false;
    let mut pos = 0;
    let mut found = None;
    for line in s.split_inclusive('\n') {
        let content = line.trim_end_matches(['\r', '\n']);
        let body = strip_comment(content).trim_start_matches('\u{feff}');
        let name = body.trim();
        if name.starts_with('[') {
            active = name.eq_ignore_ascii_case(&format!("[{section}]"))
        } else if active
            && let Some((k, _)) = body.split_once('=')
            && k.trim().eq_ignore_ascii_case(key)
        {
            found = Some(pos..pos + line.len());
            break;
        }
        pos += line.len();
    }
    if let Some(r) = found {
        s.replace_range(r, "");
    }
}

pub fn update(path: &Path, change: impl FnOnce(&mut String)) -> io::Result<()> {
    let _guard = INI_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = match fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    change(&mut s);
    write_atomic(path, &s)
}

/// Returns all lines belonging to `[section]` (excluding the header itself).
pub fn extract_section(text: &str, section: &str) -> Option<String> {
    let target = format!("[{section}]");
    let mut active = false;
    let mut seen = false;
    let mut out = String::new();
    for line in text.trim_start_matches('\u{feff}').lines() {
        let body = line.split([';', '#']).next().unwrap_or("").trim();
        if body.starts_with('[') && body.ends_with(']') {
            active = body.eq_ignore_ascii_case(&target);
            if active {
                seen = true;
            }
            continue;
        }
        if active {
            out.push_str(line);
            out.push('\n');
        }
    }
    seen.then_some(out)
}

/// Extracts `Key = Value` pairs from an old single-mod INI file, ignoring section headers,
/// comments, and any keys listed in `drop_keys` (case-insensitive).
pub fn import_section_entries(old_text: &str, drop_keys: &[&str]) -> Vec<(String, String)> {
    let mut entries = Vec::new();
    for raw_line in old_text.trim_start_matches('\u{feff}').lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with(';') || trimmed.starts_with('#') {
            continue;
        }
        let body = trimmed.split([';', '#']).next().unwrap_or("").trim();
        if body.starts_with('[') && body.ends_with(']') {
            continue;
        }
        let Some((raw_key, raw_val)) = raw_line.split_once('=') else {
            continue;
        };
        let key = raw_key.trim();
        if key.is_empty()
            || key.starts_with(';')
            || key.starts_with('#')
            || drop_keys.iter().any(|d| d.eq_ignore_ascii_case(key))
        {
            continue;
        }
        let val = raw_val.split([';', '#']).next().unwrap_or("").trim();
        entries.push((key.to_string(), val.to_string()));
    }
    entries
}

fn append_block(text: &mut String, block: &str) {
    let nl = if text.is_empty() || text.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    if !text.is_empty() {
        if !text.ends_with('\n') {
            text.push_str(nl);
        }
        if !text.ends_with("\n\n") && !text.ends_with("\r\n\r\n") {
            text.push_str(nl);
        }
    }
    if nl == "\n" {
        text.push_str(&block.replace("\r\n", "\n"));
    } else {
        for line in block.lines() {
            text.push_str(line);
            text.push_str("\r\n");
        }
    }
}

/// Ensures `[section]` exists in `ini_path` and returns its body text.
/// If `[section]` is missing:
/// - imports it once from `old_path` (read-only, dropping `drop_keys`) when `old_path` exists;
/// - otherwise appends `default_section`.
pub fn ensure_section(
    ini_path: &Path,
    section: &str,
    old_path: Option<&Path>,
    default_section: &str,
    drop_keys: &[&str],
) -> io::Result<(String, SectionSource)> {
    let _guard = INI_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut text = match fs::read_to_string(ini_path) {
        Ok(s) => s,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    if let Some(body) = extract_section(&text, section) {
        return Ok((body, SectionSource::Existing));
    }

    let (block, source) = if let Some(old) = old_path
        && let Ok(old_text) = fs::read_to_string(old)
    {
        let entries = import_section_entries(&old_text, drop_keys);
        if entries.is_empty() {
            (default_section.to_string(), SectionSource::Imported)
        } else {
            let mut b = format!("[{section}]\r\n");
            for (k, v) in entries {
                if v.is_empty() {
                    b.push_str(&format!("{k} =\r\n"));
                } else {
                    b.push_str(&format!("{k} = {v}\r\n"));
                }
            }
            (b, SectionSource::Imported)
        }
    } else {
        (default_section.to_string(), SectionSource::Defaulted)
    };

    append_block(&mut text, &block);
    write_atomic(ini_path, &text)?;
    let body = extract_section(&text, section).unwrap_or_default();
    Ok((body, source))
}

/// Startup loader for feature sections owned by mod services:
/// when Settings > Remember Options is OFF, returns the built-in defaults and
/// leaves the saved INI section untouched; when ON, behaves like [`ensure_section`].
pub fn ensure_feature_section(
    ini_path: &Path,
    section: &str,
    old_path: Option<&Path>,
    default_section: &str,
    drop_keys: &[&str],
) -> io::Result<(String, SectionSource)> {
    if !remember_options(ini_path) {
        return Ok((default_section.to_string(), SectionSource::RememberOff));
    }
    ensure_section(ini_path, section, old_path, default_section, drop_keys)
}

// ToggleKey accepts function keys, Insert/Delete/Home/End/PgUp/PgDn, Numpad keys, and ASCII letters/digits.
pub fn toggle(path: &Path) -> io::Result<u32> {
    let _ = ensure_section(
        path,
        "ModMenu",
        None,
        "[ModMenu]\r\nToggleKey = F2\r\n",
        &[],
    )?;
    if let Some(v) = read_key(path, "ModMenu", "ToggleKey")? {
        return crate::keys::parse_key(&v).ok_or_else(|| io::Error::other("invalid ToggleKey"));
    }
    Ok(113)
}

pub fn pad_combo(path: &Path) -> crate::pad::PadCombo {
    match read_key(path, "ModMenu", "ControllerOpen") {
        Ok(Some(v)) => crate::pad::PadCombo::parse(&v),
        _ => crate::pad::PadCombo::RbLeft,
    }
}

pub fn menu_scale(path: &Path) -> crate::menu::MenuScale {
    match read_key(path, "ModMenu", "MenuScale") {
        Ok(Some(v)) => crate::menu::MenuScale::parse(&v),
        _ => Default::default(),
    }
}

pub fn language(path: &Path) -> crate::i18n::Language {
    match read_key(path, "ModMenu", "Language") {
        Ok(Some(v)) => crate::i18n::Language::parse(&v).unwrap_or_default(),
        _ => Default::default(),
    }
}

pub fn button_icons(path: &Path) -> crate::i18n::ButtonIcons {
    match read_key(path, "ModMenu", "ButtonIcons") {
        Ok(Some(v)) => crate::i18n::ButtonIcons::parse(&v),
        _ => Default::default(),
    }
}

pub fn remember_options(path: &Path) -> bool {
    match read_key(path, "ModMenu", "RememberOptions") {
        Ok(Some(v)) => match v.trim().to_ascii_lowercase().as_str() {
            "false" | "0" | "no" | "off" => false,
            _ => true,
        },
        _ => true,
    }
}

/// All `Key = Value` pairs of `[section]` (later lines override earlier ones).
pub fn section_values(path: &Path, section: &str) -> io::Result<Vec<(String, String)>> {
    let _guard = INI_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let text = match fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut active = false;
    let mut out: Vec<(String, String)> = Vec::new();
    for l in text.trim_start_matches('\u{feff}').lines() {
        let l = strip_comment(l).trim();
        if l.starts_with('[') {
            active = l.eq_ignore_ascii_case(&format!("[{section}]"));
        } else if active
            && let Some((k, v)) = l.split_once('=')
        {
            let k = k.trim();
            if k.is_empty() {
                continue;
            }
            if let Some(cur) = out.iter_mut().find(|(ek, _)| ek.eq_ignore_ascii_case(k)) {
                cur.1 = v.trim().to_string();
            } else {
                out.push((k.to_string(), v.trim().to_string()));
            }
        }
    }
    Ok(out)
}

pub fn read_key(path: &Path, section: &str, key: &str) -> io::Result<Option<String>> {
    let _guard = INI_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let text = match fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut active = false;
    for l in text.trim_start_matches('\u{feff}').lines() {
        let l = l.split([';', '#']).next().unwrap_or("").trim();
        if l.starts_with('[') {
            active = l.eq_ignore_ascii_case(&format!("[{section}]"));
        } else if active
            && let Some((k, v)) = l.split_once('=')
            && k.trim().eq_ignore_ascii_case(key)
        {
            return Ok(Some(v.trim().to_string()));
        }
    }
    Ok(None)
}

#[derive(Default)]
pub struct SaveTimer(Option<u64>);
impl SaveTimer {
    pub fn due(&mut self, changed: bool, now: u64) -> bool {
        if changed {
            self.0 = Some(now + 300)
        }
        if self.0.is_some_and(|t| now >= t) {
            self.0 = None;
            true
        } else {
            false
        }
    }
}
