//! Background GitHub release update check and Home-screen update banner.
//!
//! Privacy/security: the only network request is an unauthenticated HTTPS GET
//! to the fixed GitHub API endpoint below using WinHTTP. No tokens, game data,
//! settings or saves are ever sent. The response is capped at 1 MiB and only
//! the top-level `tag_name` string is read; the release page URL is built
//! locally from a strictly validated version tag, never taken from the JSON.
//! Missing/private repos (404), rate limits, offline errors and malformed
//! responses are silent no-ops (one rate-limited log line, no user error).

use std::cmp::Ordering;
#[cfg(test)]
use std::cell::RefCell;
use std::ffi::c_void;
use std::fmt;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

#[allow(dead_code)]
pub const RELEASE_API_URL: &str =
    "https://api.github.com/repos/33noah3/nModMenu/releases/latest";
pub const RELEASE_API_HOST: &str = "api.github.com";
pub const RELEASE_API_PATH: &str = "/repos/33noah3/nModMenu/releases/latest";
pub const RELEASE_PAGE_PREFIX: &str = "https://github.com/33noah3/nModMenu/releases/tag/";
pub const USER_AGENT: &str = "nModMenu-UpdateCheck/1.0";
pub const UPDATE_LABEL: &str = "New update available";

/// Only the public release tag is inspected; the response body is bounded.
const MAX_RESPONSE_BYTES: usize = 1024 * 1024;
const MAX_TAG_LEN: usize = 32;
const CHECK_DELAY: Duration = Duration::from_secs(5);
// GitHub allows 60 anonymous requests per hour and IP address.
const RECHECK_INTERVAL: Duration = Duration::from_secs(60 * 60);
const LOG_REPEAT_INTERVAL: Duration = Duration::from_secs(15 * 60);
// Connect ~4.5s; resolve+connect+send+receive worst case 14.5s.
const RESOLVE_TIMEOUT_MS: i32 = 3_000;
const CONNECT_TIMEOUT_MS: i32 = 4_500;
const SEND_TIMEOUT_MS: i32 = 3_500;
const RECEIVE_TIMEOUT_MS: i32 = 3_500;

// ---------------------------------------------------------------------------
// Version parsing and ordering
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Pre {
    /// alpha = 1, beta = 2, rc = 3 (stable has no `Pre` and sorts above all).
    rank: u8,
    num: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pre: Option<Pre>,
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.major
            .cmp(&other.major)
            .then(self.minor.cmp(&other.minor))
            .then(self.patch.cmp(&other.patch))
            .then_with(|| match (&self.pre, &other.pre) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => a.rank.cmp(&b.rank).then(a.num.cmp(&b.num)),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if let Some(p) = self.pre {
            let kind = match p.rank {
                1 => "alpha",
                2 => "beta",
                _ => "rc",
            };
            write!(f, "-{kind}.{}", p.num)?;
        }
        Ok(())
    }
}

fn parse_num(s: &str) -> Option<u64> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<u64>().ok()
}

fn parse_pre(p: &str) -> Option<Pre> {
    let (kind, num) = match p.split_once('.') {
        Some((kind, num)) => (kind, parse_num(num)?),
        None => (p, 0),
    };
    let rank = match kind.to_ascii_lowercase().as_str() {
        "alpha" => 1,
        "beta" => 2,
        "rc" => 3,
        _ => return None,
    };
    Some(Pre { rank, num })
}

/// Parses `1.0.0` / `v1.0.0` with optional `-alpha.N`, `-beta.N` or `-rc.N`.
/// Invalid tags return `None` and are ignored by the update notice.
pub fn parse_version(tag: &str) -> Option<Version> {
    if tag.is_empty() || tag.len() > MAX_TAG_LEN || !tag.is_ascii() {
        return None;
    }
    let s = tag
        .strip_prefix('v')
        .or_else(|| tag.strip_prefix('V'))
        .unwrap_or(tag);
    let (core, pre) = match s.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (s, None),
    };
    let mut parts = core.split('.');
    let major = parse_num(parts.next()?)?;
    let minor = parse_num(parts.next()?)?;
    let patch = match parts.next() {
        Some(p) => parse_num(p)?,
        None => 0,
    };
    if parts.next().is_some() {
        return None;
    }
    let pre = match pre {
        Some(p) => Some(parse_pre(p)?),
        None => None,
    };
    Some(Version {
        major,
        minor,
        patch,
        pre,
    })
}

pub fn current_version() -> Version {
    parse_version(env!("CARGO_PKG_VERSION")).expect("Cargo.toml version must be valid")
}

/// Formats the running app version for the Home update notice. Cargo requires a
/// three-part SemVer internally, while public tags use the short `v1.0` shape.
pub fn current_version_tag() -> String {
    let v = current_version();
    if v.patch == 0 && v.pre.is_none() {
        format!("v{}.{}", v.major, v.minor)
    } else {
        format!("v{}", v)
    }
}

pub fn is_newer(remote_tag: &str, current: &Version) -> bool {
    parse_version(remote_tag).is_some_and(|remote| remote > *current)
}

/// Strict allowlist for a release tag used in a URL path segment: optional
/// `v`, ASCII alnum/`.``_``-`, bounded length, and a valid version shape.
/// Rejects slashes, quotes, spaces, query/fragment characters and `..` paths.
pub fn validate_tag(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= MAX_TAG_LEN
        && tag.is_ascii()
        && tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        && parse_version(tag).is_some()
}

/// Builds the fixed GitHub release page URL for a validated tag.
pub fn release_url(tag: &str) -> Option<String> {
    validate_tag(tag).then(|| format!("{RELEASE_PAGE_PREFIX}{tag}"))
}

// ---------------------------------------------------------------------------
// Minimal robust JSON extraction for the top-level `tag_name`
// ---------------------------------------------------------------------------

fn skip_ws(b: &[u8], i: &mut usize) {
    while matches!(b.get(*i), Some(b' ' | b'\t' | b'\r' | b'\n')) {
        *i += 1;
    }
}

fn parse_hex4(b: &[u8], i: &mut usize) -> Option<u16> {
    let mut v: u16 = 0;
    for _ in 0..4 {
        let c = *b.get(*i)?;
        *i += 1;
        let d = match c {
            b'0'..=b'9' => (c - b'0') as u16,
            b'a'..=b'f' => (c - b'a' + 10) as u16,
            b'A'..=b'F' => (c - b'A' + 10) as u16,
            _ => return None,
        };
        v = (v << 4) | d;
    }
    Some(v)
}

fn parse_string(b: &[u8], i: &mut usize) -> Option<String> {
    if b.get(*i) != Some(&b'"') {
        return None;
    }
    *i += 1;
    let mut out = String::new();
    let mut seg = *i;
    while let Some(&c) = b.get(*i) {
        match c {
            b'"' => {
                out.push_str(std::str::from_utf8(&b[seg..*i]).ok()?);
                *i += 1;
                return Some(out);
            }
            b'\\' => {
                out.push_str(std::str::from_utf8(&b[seg..*i]).ok()?);
                *i += 1;
                let e = *b.get(*i)?;
                *i += 1;
                match e {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{8}'),
                    b'f' => out.push('\u{c}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let hi = parse_hex4(b, i)?;
                        if (0xD800..=0xDBFF).contains(&hi) {
                            if b.get(*i) != Some(&b'\\') || b.get(*i + 1) != Some(&b'u') {
                                return None;
                            }
                            *i += 2;
                            let lo = parse_hex4(b, i)?;
                            if !(0xDC00..=0xDFFF).contains(&lo) {
                                return None;
                            }
                            let code = 0x10000
                                + (((hi - 0xD800) as u32) << 10)
                                + (lo - 0xDC00) as u32;
                            out.push(char::from_u32(code)?);
                        } else if (0xDC00..=0xDFFF).contains(&hi) {
                            return None;
                        } else {
                            out.push(char::from_u32(hi as u32)?);
                        }
                    }
                    _ => return None,
                }
                seg = *i;
            }
            c if c < 0x20 => return None,
            _ => *i += 1,
        }
    }
    None
}

fn parse_number(b: &[u8], i: &mut usize) -> Option<()> {
    if b.get(*i) == Some(&b'-') {
        *i += 1;
    }
    let start = *i;
    while matches!(b.get(*i), Some(b'0'..=b'9')) {
        *i += 1;
    }
    if *i == start {
        return None;
    }
    if b.get(*i) == Some(&b'.') {
        *i += 1;
        let frac = *i;
        while matches!(b.get(*i), Some(b'0'..=b'9')) {
            *i += 1;
        }
        if *i == frac {
            return None;
        }
    }
    if matches!(b.get(*i), Some(b'e' | b'E')) {
        *i += 1;
        if matches!(b.get(*i), Some(b'+' | b'-')) {
            *i += 1;
        }
        let exp = *i;
        while matches!(b.get(*i), Some(b'0'..=b'9')) {
            *i += 1;
        }
        if *i == exp {
            return None;
        }
    }
    Some(())
}

fn skip_literal(b: &[u8], i: &mut usize, lit: &[u8]) -> Option<()> {
    if b.get(*i..*i + lit.len()) == Some(lit) {
        *i += lit.len();
        Some(())
    } else {
        None
    }
}

fn skip_value(b: &[u8], i: &mut usize, depth: u32) -> Option<()> {
    if depth > 32 {
        return None;
    }
    skip_ws(b, i);
    match *b.get(*i)? {
        b'"' => {
            parse_string(b, i)?;
            Some(())
        }
        b'{' => {
            *i += 1;
            skip_ws(b, i);
            if b.get(*i) == Some(&b'}') {
                *i += 1;
                return Some(());
            }
            loop {
                skip_ws(b, i);
                parse_string(b, i)?;
                skip_ws(b, i);
                if b.get(*i) != Some(&b':') {
                    return None;
                }
                *i += 1;
                skip_value(b, i, depth + 1)?;
                skip_ws(b, i);
                match b.get(*i) {
                    Some(b',') => *i += 1,
                    Some(b'}') => {
                        *i += 1;
                        return Some(());
                    }
                    _ => return None,
                }
            }
        }
        b'[' => {
            *i += 1;
            skip_ws(b, i);
            if b.get(*i) == Some(&b']') {
                *i += 1;
                return Some(());
            }
            loop {
                skip_value(b, i, depth + 1)?;
                skip_ws(b, i);
                match b.get(*i) {
                    Some(b',') => *i += 1,
                    Some(b']') => {
                        *i += 1;
                        return Some(());
                    }
                    _ => return None,
                }
            }
        }
        b't' => skip_literal(b, i, b"true"),
        b'f' => skip_literal(b, i, b"false"),
        b'n' => skip_literal(b, i, b"null"),
        b'-' | b'0'..=b'9' => parse_number(b, i),
        _ => None,
    }
}

/// Extracts the top-level `tag_name` string from a GitHub release JSON object
/// without pulling in a JSON/serde dependency. Returns `None` for malformed
/// JSON, a non-object root, a missing/non-string `tag_name` or trailing junk.
pub fn extract_tag_name(json: &str) -> Option<String> {
    let b = json.as_bytes();
    let mut i = 0;
    skip_ws(b, &mut i);
    if b.get(i) != Some(&b'{') {
        return None;
    }
    i += 1;
    skip_ws(b, &mut i);
    if b.get(i) == Some(&b'}') {
        return None;
    }
    let mut tag = None;
    loop {
        skip_ws(b, &mut i);
        let key = parse_string(b, &mut i)?;
        skip_ws(b, &mut i);
        if b.get(i) != Some(&b':') {
            return None;
        }
        i += 1;
        skip_ws(b, &mut i);
        if key == "tag_name" {
            if b.get(i) != Some(&b'"') {
                return None;
            }
            let value = parse_string(b, &mut i)?;
            if tag.is_none() {
                tag = Some(value);
            }
        } else {
            skip_value(b, &mut i, 0)?;
        }
        skip_ws(b, &mut i);
        match b.get(i) {
            Some(b',') => i += 1,
            Some(b'}') => {
                i += 1;
                break;
            }
            _ => return None,
        }
    }
    skip_ws(b, &mut i);
    if i != b.len() {
        return None;
    }
    tag
}

// ---------------------------------------------------------------------------
// Pure outcome/state machine
// ---------------------------------------------------------------------------

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum CheckOutcome {
    UpdateAvailable { tag: String },
    UpToDate,
    NotFound,
    RateLimited,
    Offline,
    Invalid,
}

/// Evaluates an HTTP status + body against the running app version.
/// No alert is produced for 404/403/429, transport errors, invalid JSON/tags
/// or when the remote version is not strictly newer than `current`.
pub fn evaluate_response(status: u32, body: &str, current: &Version) -> CheckOutcome {
    match status {
        404 => return CheckOutcome::NotFound,
        403 | 429 => return CheckOutcome::RateLimited,
        200 => {}
        _ => return CheckOutcome::Invalid,
    }
    let Some(tag) = extract_tag_name(body) else {
        return CheckOutcome::Invalid;
    };
    if !validate_tag(&tag) {
        return CheckOutcome::Invalid;
    }
    if is_newer(&tag, current) {
        CheckOutcome::UpdateAvailable { tag }
    } else {
        CheckOutcome::UpToDate
    }
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct UpdateState {
    outcome: Option<CheckOutcome>,
}

impl UpdateState {
    /// A failed recheck keeps an update that was already found.
    pub fn apply(&mut self, outcome: CheckOutcome) {
        let failed = matches!(
            outcome,
            CheckOutcome::RateLimited | CheckOutcome::Offline | CheckOutcome::Invalid
        );
        if failed && self.banner_tag().is_some() {
            return;
        }
        self.outcome = Some(outcome);
    }

    pub fn banner_tag(&self) -> Option<&str> {
        match self.outcome.as_ref() {
            Some(CheckOutcome::UpdateAvailable { tag }) if validate_tag(tag) => Some(tag),
            _ => None,
        }
    }
}

fn should_check(
    now: Instant,
    session_start: Instant,
    last_started: Option<Instant>,
    in_flight: bool,
) -> bool {
    if in_flight {
        return false;
    }
    if now.saturating_duration_since(session_start) < CHECK_DELAY {
        return false;
    }
    match last_started {
        Some(t) if now.saturating_duration_since(t) < RECHECK_INTERVAL => false,
        _ => true,
    }
}

fn outcome_log(outcome: &CheckOutcome, current: &Version) -> String {
    match outcome {
        CheckOutcome::UpdateAvailable { tag } => {
            format!("update: new release {tag} available (current v{current})")
        }
        CheckOutcome::UpToDate => format!("update: up to date (current v{current})"),
        CheckOutcome::NotFound => {
            "update: no public release (http 404; private repo or no release)".to_string()
        }
        CheckOutcome::RateLimited => "update: skipped (api rate limited, http 403/429)".to_string(),
        CheckOutcome::Offline => "update: skipped (offline or request failed)".to_string(),
        CheckOutcome::Invalid => "update: skipped (invalid response)".to_string(),
    }
}

// ---------------------------------------------------------------------------
// Global background state and session scheduling
// ---------------------------------------------------------------------------

struct Global {
    state: UpdateState,
    in_flight: bool,
    last_started: Option<Instant>,
    session_started: Option<Instant>,
    last_log: Option<(String, Instant)>,
}

fn global() -> &'static Mutex<Global> {
    static GLOBAL: OnceLock<Mutex<Global>> = OnceLock::new();
    GLOBAL.get_or_init(|| {
        Mutex::new(Global {
            state: UpdateState::default(),
            in_flight: false,
            last_started: None,
            session_started: None,
            last_log: None,
        })
    })
}

fn lock_global() -> std::sync::MutexGuard<'static, Global> {
    global().lock().unwrap_or_else(|e| e.into_inner())
}

/// Marks the start of a menu session; the first check starts after a short
/// 5-second delay so opening the menu is never delayed or blocked.
pub fn on_session_start() {
    if let Ok(mut g) = global().lock() {
        g.session_started = Some(Instant::now());
    }
}

/// Non-blocking scheduler tick; call from the UI loop. Spawns at most one
/// background WinHTTP check at a time and never more than one per hour.
pub fn poll_background() {
    let now = Instant::now();
    let should_spawn = {
        let mut g = lock_global();
        let Some(session_start) = g.session_started else {
            return;
        };
        if !should_check(now, session_start, g.last_started, g.in_flight) {
            return;
        }
        g.in_flight = true;
        g.last_started = Some(now);
        true
    };
    if !should_spawn {
        return;
    }
    let launched = std::thread::Builder::new()
        .name("nModMenu-update".to_string())
        .spawn(|| {
            let current = current_version();
            let outcome = match fetch_release() {
                Ok((status, body)) => evaluate_response(status, &body, &current),
                Err(FetchError::Invalid) => CheckOutcome::Invalid,
                Err(FetchError::Transport) => CheckOutcome::Offline,
            };
            finish_check(outcome, current);
        });
    if launched.is_err() {
        let mut g = lock_global();
        g.in_flight = false;
    }
}

fn finish_check(outcome: CheckOutcome, current: Version) {
    let msg = outcome_log(&outcome, &current);
    let now = Instant::now();
    let (should_log, line) = {
        let mut g = lock_global();
        g.in_flight = false;
        g.state.apply(outcome);
        let should_log = match &g.last_log {
            Some((last, at)) => last != &msg || now.saturating_duration_since(*at) >= LOG_REPEAT_INTERVAL,
            None => true,
        };
        if should_log {
            g.last_log = Some((msg.clone(), now));
        }
        (should_log, msg)
    };
    if should_log {
        crate::log(line);
    }
}

/// Latest validated tag for the Home banner, if an update is available.
pub fn current_banner_tag() -> Option<String> {
    lock_global()
        .state
        .banner_tag()
        .map(str::to_string)
}

/// Copies the background result into the open menu. When the banner appears
/// (or disappears) while Home is visible, the cursor/scroll shift keeps the
/// user's selected row unchanged.
pub fn sync_menu(m: &mut crate::menu::Menu) {
    let tag = current_banner_tag();
    if m.update_tag != tag {
        m.set_update_notice(tag);
    }
}

// ---------------------------------------------------------------------------
// WinHTTP fetch (fixed HTTPS endpoint, no redirects/cookies/auth)
// ---------------------------------------------------------------------------

enum FetchError {
    Transport,
    Invalid,
}

struct Handle(*mut c_void);
impl Handle {
    fn new(p: *mut c_void) -> Option<Self> {
        (!p.is_null()).then_some(Self(p))
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn fetch_release() -> Result<(u32, String), FetchError> {
    unsafe {
        let agent = wide(USER_AGENT);
        let session = Handle::new(WinHttpOpen(
            PCWSTR(agent.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))
        .ok_or(FetchError::Transport)?;
        WinHttpSetTimeouts(
            session.0,
            RESOLVE_TIMEOUT_MS,
            CONNECT_TIMEOUT_MS,
            SEND_TIMEOUT_MS,
            RECEIVE_TIMEOUT_MS,
        )
        .map_err(|_| FetchError::Transport)?;
        let host = wide(RELEASE_API_HOST);
        let connect = Handle::new(WinHttpConnect(session.0, PCWSTR(host.as_ptr()), 443, 0))
            .ok_or(FetchError::Transport)?;
        let verb = wide("GET");
        let path = wide(RELEASE_API_PATH);
        let request = Handle::new(WinHttpOpenRequest(
            connect.0,
            PCWSTR(verb.as_ptr()),
            PCWSTR(path.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))
        .ok_or(FetchError::Transport)?;
        let flags: u32 =
            WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION;
        WinHttpSetOption(
            Some(request.0 as *const c_void),
            WINHTTP_OPTION_DISABLE_FEATURE,
            Some(&flags.to_ne_bytes()),
        )
        .map_err(|_| FetchError::Transport)?;
        let policy: u32 = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
        WinHttpSetOption(
            Some(request.0 as *const c_void),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(&policy.to_ne_bytes()),
        )
        .map_err(|_| FetchError::Transport)?;
        let headers: Vec<u16> = format!(
            "User-Agent: {USER_AGENT}\r\nAccept: application/vnd.github+json\r\n"
        )
        .encode_utf16()
        .collect();
        WinHttpSendRequest(request.0, Some(&headers), None, 0, 0, 0)
            .map_err(|_| FetchError::Transport)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut())
            .map_err(|_| FetchError::Transport)?;
        let mut status: u32 = 0;
        let mut len = std::mem::size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut status as *mut u32).cast()),
            &mut len,
            std::ptr::null_mut(),
        )
        .map_err(|_| FetchError::Transport)?;
        if status != 200 {
            return Ok((status, String::new()));
        }
        let mut body = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let mut read: u32 = 0;
            WinHttpReadData(
                request.0,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut read,
            )
            .map_err(|_| FetchError::Transport)?;
            if read == 0 {
                break;
            }
            if body.len() + read as usize > MAX_RESPONSE_BYTES {
                return Err(FetchError::Invalid);
            }
            body.extend_from_slice(&buf[..read as usize]);
        }
        let text = String::from_utf8(body).map_err(|_| FetchError::Invalid)?;
        Ok((status, text))
    }
}

// ---------------------------------------------------------------------------
// Default-browser opening (testable/injectable; tests never open a browser)
// ---------------------------------------------------------------------------

fn real_open_url(url: &str) -> bool {
    unsafe {
        let op = wide("open");
        let file = wide(url);
        let result = ShellExecuteW(
            None,
            PCWSTR(op.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
        (result.0 as isize) > 32
    }
}

fn open_url_default(url: &str) -> bool {
    #[cfg(test)]
    {
        let captured = TEST_OPEN_LOG.with(|cell| {
            let mut b = cell.borrow_mut();
            if let Some(log) = b.as_mut() {
                log.push(url.to_string());
                Some(true)
            } else {
                None
            }
        });
        if let Some(ok) = captured {
            return ok;
        }
    }
    real_open_url(url)
}

/// Validates the tag, builds the fixed release URL and opens it with the
/// injected opener. Invalid tags never call the opener.
pub fn open_release_with(tag: &str, opener: &mut dyn FnMut(&str) -> bool) -> bool {
    let Some(url) = release_url(tag) else {
        crate::log("update: refused invalid release tag for browser open");
        return false;
    };
    if opener(&url) {
        true
    } else {
        crate::log(format!("update: failed to open release page for {tag}"));
        false
    }
}

pub fn open_release_tag(tag: &str) -> bool {
    open_release_with(tag, &mut open_url_default)
}

#[cfg(test)]
thread_local! {
    static TEST_OPEN_LOG: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
}

#[cfg(test)]
fn capture_opens<R>(run: impl FnOnce() -> R) -> (R, Vec<String>) {
    TEST_OPEN_LOG.with(|cell| *cell.borrow_mut() = Some(Vec::new()));
    let result = run();
    let log = TEST_OPEN_LOG.with(|cell| cell.borrow_mut().take().unwrap_or_default());
    (result, log)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_parse_and_ordering() {
        let v = |s: &str| parse_version(s).unwrap();
        assert_eq!(v("v1.0.0"), v("1.0.0"));
        assert_eq!(v("V1.0.0"), v("1.0.0"));
        assert_eq!(v("v1.0"), v("1.0.0"));
        assert_eq!(v("1.0"), v("1.0.0"));
        assert_eq!(v("v1.2.3-beta.10").major, 1);
        assert_eq!(v("v1.2.3-beta.10").minor, 2);
        assert_eq!(v("v1.2.3-beta.10").patch, 3);

        for bad in [
            "",
            "v",
            "v1",
            "1.0.0.0",
            "v1.0.x",
            "v1.0.0-foo",
            "v1.0.0-alpha.",
            "v1.0.0-rc.2.1",
            "v1.0.0+build",
            " 1.0.0",
            "1.0.0 ",
            "v1.0.0/../../evil",
            "v1.0.0-",
            "v",
            "v18446744073709551616.0.0",
        ] {
            assert!(parse_version(bad).is_none(), "should reject {bad:?}");
        }

        let ordered = [
            "v1.0.0-alpha.1",
            "v1.0.0-alpha.2",
            "v1.0.0-alpha.10",
            "v1.0.0-beta.1",
            "v1.0.0-beta.2",
            "v1.0.0-beta.9",
            "v1.0.0-beta.10",
            "v1.0.0-rc.1",
            "v1.0.0-rc.2",
            "v1.0.0",
            "v1.0.1",
            "v1.1.0",
            "v2.0.0",
        ];
        for pair in ordered.windows(2) {
            assert!(
                v(pair[0]) < v(pair[1]),
                "{} should sort before {}",
                pair[0],
                pair[1]
            );
        }
        assert_eq!(v("v1.0.0-beta.10"), v("1.0.0-beta.10"));
        assert!(v("v1.0.0-alpha.10") < v("v1.0.0-beta.2"));
        assert!(v("v1.0.0-beta.10") > v("v1.0.0-beta.9"));
    }

    #[test]
    fn current_version_and_newer_checks() {
        let current = current_version();
        assert_eq!(current.major, 1);
        assert_eq!(current.minor, 2);
        assert_eq!(current.patch, 1);
        assert_eq!(current.pre, None);
        assert_eq!(env!("CARGO_PKG_VERSION"), "1.2.1");
        assert!(!is_newer("v1.2.1", &current), "stable should not alert itself");
        assert!(!is_newer("v1.2", &current), "short stable tag should not alert itself");
        assert_eq!(current_version_tag(), "v1.2.1");
        assert!(!is_newer("v1.2.1-rc.3", &current), "prerelease older than stable");
        assert!(!is_newer("v0.9.9", &current));
        assert!(!is_newer("not-a-version", &current));
        assert!(is_newer("v1.2.2", &current));
        assert!(is_newer("1.2.2-beta.1", &current));
        assert!(is_newer("v1.3.0", &current));
        assert!(is_newer("v1.3", &current));
        assert!(is_newer("v2.0.0-alpha.1", &current));
    }

    #[test]
    fn extracts_tag_from_github_json_without_serde() {
        let json = r#"{
            "url": "https://api.github.com/repos/33noah3/nModMenu/releases/1",
            "id": 123,
            "draft": false,
            "prerelease": false,
            "assets": [{"name": "x", "size": 12}, {"nested": {"a": [1, 2, null, true]}}],
            "author": {"login": "noah", "html_url": "https://example.invalid"},
            "tag_name": "v1.0.1",
            "name": "Release v1.0.1"
        }"#;
        assert_eq!(extract_tag_name(json).as_deref(), Some("v1.0.1"));

        // A body string containing a fake tag_name key must not be picked up.
        let spoof = r#"{
            "name": "tag_name\": \"v9.9.9\"",
            "body": "{\"tag_name\":\"v9.9.9\"}",
            "tag_name": "v1.0.2",
            "draft": false
        }"#;
        assert_eq!(extract_tag_name(spoof).as_deref(), Some("v1.0.2"));

        // Unicode escapes decode before validation.
        assert_eq!(
            extract_tag_name(r#"{"tag_name":"v1.0.\u0031"}"#).as_deref(),
            Some("v1.0.1")
        );
        // Slash escaped in JSON decodes and is rejected by validate_tag later.
        assert_eq!(
            extract_tag_name(r#"{"tag_name":"v1.0.1\/evil"}"#).as_deref(),
            Some("v1.0.1/evil")
        );

        for bad in [
            "",
            "[]",
            "{}",
            r#"{"tag_name":null}"#,
            r#"{"tag_name":123}"#,
            r#"{"name":"v1.0.1"}"#,
            r#"{"tag_name":"v1.0.1""#,
            r#"{"tag_name":"v1.0.1"} trailing"#,
            r#"{"tag_name":"v1.0.1",}"#,
            "not json",
        ] {
            assert_eq!(extract_tag_name(bad), None, "bad json {bad:?}");
        }
    }

    #[test]
    fn tag_validation_and_safe_url_build() {
        assert_eq!(validate_tag("v1.0.1"), true);
        assert_eq!(validate_tag("1.0.1-beta.2"), true);
        assert_eq!(
            release_url("v1.0.1").as_deref(),
            Some("https://github.com/33noah3/nModMenu/releases/tag/v1.0.1")
        );
        for bad in [
            "",
            "v1.0.1/../../evil",
            "v1.0.1?x=1",
            "v1.0.1#frag",
            "v1.0.1%2f..%2f",
            "v1.0.1\"",
            "v1.0.1 evil",
            "https://evil.invalid/",
            "//evil.invalid/v1.0.1",
            "javascript:alert(1)",
            "v1.0.1\\evil",
            "v1.0.1..v1.0.2",
            "../../../v1.0.1",
            &format!("v1.0.{}", "1".repeat(40)),
        ] {
            assert!(!validate_tag(bad), "tag {bad:?} must be rejected");
            assert!(release_url(bad).is_none(), "url for {bad:?}");
        }
    }

    #[test]
    fn injected_opener_receives_fixed_url_and_never_runs_for_bad_tags() {
        let mut calls = Vec::new();
        let ok = open_release_with("v1.0.1", &mut |url| {
            calls.push(url.to_string());
            true
        });
        assert!(ok);
        assert_eq!(
            calls,
            ["https://github.com/33noah3/nModMenu/releases/tag/v1.0.1"]
        );

        let mut fail_calls = Vec::new();
        assert!(!open_release_with("v1.0.2", &mut |url| {
            fail_calls.push(url.to_string());
            false
        }));
        assert_eq!(fail_calls.len(), 1);

        let mut bad_calls = Vec::new();
        for bad in ["v1.0.1/../../evil", "https://evil.invalid", "v1.0.1\" onmouseover=\"x"] {
            assert!(!open_release_with(bad, &mut |url| {
                bad_calls.push(url.to_string());
                true
            }));
        }
        assert!(bad_calls.is_empty());
    }

    #[test]
    fn outcome_state_machine_only_alerts_when_newer() {
        let current = current_version();
        let newer = r#"{"tag_name":"v1.2.2"}"#;
        let same = r#"{"tag_name":"v1.2.1"}"#;
        let older = r#"{"tag_name":"v0.9.9"}"#;
        let invalid_tag = r#"{"tag_name":"v1.2.2/../../evil"}"#;

        assert_eq!(
            evaluate_response(200, newer, &current),
            CheckOutcome::UpdateAvailable { tag: "v1.2.2".into() }
        );
        assert_eq!(evaluate_response(200, same, &current), CheckOutcome::UpToDate);
        assert_eq!(evaluate_response(200, older, &current), CheckOutcome::UpToDate);
        assert_eq!(evaluate_response(404, newer, &current), CheckOutcome::NotFound);
        assert_eq!(evaluate_response(403, newer, &current), CheckOutcome::RateLimited);
        assert_eq!(evaluate_response(429, newer, &current), CheckOutcome::RateLimited);
        assert_eq!(evaluate_response(500, newer, &current), CheckOutcome::Invalid);
        assert_eq!(evaluate_response(200, "", &current), CheckOutcome::Invalid);
        assert_eq!(evaluate_response(200, "{}", &current), CheckOutcome::Invalid);
        assert_eq!(evaluate_response(200, invalid_tag, &current), CheckOutcome::Invalid);

        let mut state = UpdateState::default();
        assert_eq!(state.banner_tag(), None);
        for outcome in [
            CheckOutcome::NotFound,
            CheckOutcome::RateLimited,
            CheckOutcome::Offline,
            CheckOutcome::Invalid,
            CheckOutcome::UpToDate,
        ] {
            state.apply(outcome);
            assert_eq!(state.banner_tag(), None);
        }
        state.apply(CheckOutcome::UpdateAvailable { tag: "v1.2.2".into() });
        assert_eq!(state.banner_tag(), Some("v1.2.2"));
        for failure in [CheckOutcome::Offline, CheckOutcome::RateLimited, CheckOutcome::Invalid] {
            state.apply(failure);
            assert_eq!(state.banner_tag(), Some("v1.2.2"), "failed recheck keeps the banner");
        }
        for gone in [CheckOutcome::UpToDate, CheckOutcome::NotFound] {
            state.apply(CheckOutcome::UpdateAvailable { tag: "v1.2.2".into() });
            state.apply(gone);
            assert_eq!(state.banner_tag(), None, "a definite answer clears the banner");
        }
        state.apply(CheckOutcome::UpdateAvailable { tag: "bad tag/evil".into() });
        assert_eq!(state.banner_tag(), None, "invalid tag never banners");
    }

    #[test]
    fn scheduler_delay_and_throttle() {
        let start = Instant::now();
        assert!(!should_check(start + Duration::from_secs(4), start, None, false));
        assert!(should_check(start + Duration::from_secs(5), start, None, false));
        assert!(!should_check(start + Duration::from_secs(5), start, None, true));
        let last = start + Duration::from_secs(5);
        assert!(!should_check(last + Duration::from_secs(60 * 60 - 1), start, Some(last), false));
        assert!(should_check(last + Duration::from_secs(60 * 60), start, Some(last), false));
    }

    #[test]
    fn home_banner_row_appears_without_breaking_selection() {
        use crate::core::tab::Widget;
        use crate::keys::{ENTER, FAV};
        let mut m = crate::menu::Menu::fake();
        let base_count = m.count();
        assert_eq!(m.home_name(0), "Search");
        assert_eq!(m.row_view(0).label, "Search");
        assert!(m.fav_target_at(m.home_index("Weapons")).is_some());
        assert!(!m.row_view(0).label.contains(UPDATE_LABEL));

        m.row = m.home_index("Weapons");
        let before = m.clone();
        let ((), opens) = capture_opens(|| {
            assert!(m.set_update_notice(Some("v1.2.2".into())));
            assert!(before != m, "menu equality changes so the frame repaints");
            assert_eq!(m.count(), base_count + 1);
            assert_eq!(m.home_count(), base_count + 1);
            assert_eq!(m.home_name(0), UPDATE_LABEL);
            assert_eq!(m.home_name(m.row), "Weapons", "selection stays on Weapons");
            assert_eq!(m.row, before.row + 1);
            let view = m.row_view(0);
            assert_eq!(view.label, UPDATE_LABEL);
            assert!(matches!(
                &view.widget,
                Widget::HomeUpdate { version } if version == "v1.2.2"
            ));
            assert_eq!(m.home_name(1), "Search");
            assert_eq!(m.home_name(2), "Favorites");
            assert!(m.fav_target_at(0).is_none(), "banner is non-favoritable");
            assert!(m.focused_fav_target().is_none() || m.row != 0);
            let headers: Vec<_> = m
                .entries()
                .into_iter()
                .filter_map(|e| match e {
                    crate::menu::Entry::Header(h) => Some(h),
                    _ => None,
                })
                .collect();
            assert_eq!(headers, ["Browse", "Menu"]);
            assert_eq!(m.home_menu_start(), base_count);

            // Non-favoritable: F on the banner does nothing.
            m.row = 0;
            let fav_before = m.favorites.clone();
            m.press(FAV);
            assert_eq!(m.favorites, fav_before);

            // Enter on the banner calls the injected opener with the fixed URL
            // and stays on Home; it never launches a real browser in tests.
            m.row = 0;
            assert!(!m.press(ENTER));
            assert_eq!(m.page, crate::menu::HOME_PAGE);
        });
        assert_eq!(
            opens,
            ["https://github.com/33noah3/nModMenu/releases/tag/v1.2.2"]
        );

        // Clearing restores the original Home layout and cursor.
        m.set_update_notice(None);
        assert_eq!(m.count(), base_count);
        assert_eq!(m.home_name(0), "Search");
        assert_eq!(m.row, 0);

        // Invalid tags are rejected and never show a banner.
        assert!(!m.set_update_notice(Some("v1.2.2/../../evil".into())));
        assert_eq!(m.count(), base_count);
        assert_eq!(m.row_view(0).label, "Search");
    }

    #[test]
    fn update_label_is_translated_in_all_locales() {
        use crate::i18n::{tr, Language};
        for lang in Language::ALL {
            let label = tr(lang, UPDATE_LABEL);
            if lang == Language::En {
                assert_eq!(label, UPDATE_LABEL);
            } else {
                assert_ne!(label, UPDATE_LABEL, "{} needs a translation", lang.code());
            }
        }
    }

    #[test]
    fn home_banner_keeps_existing_home_navigation() {
        use crate::keys::{DOWN, ENTER};
        let mut m = crate::menu::Menu::fake();
        m.set_update_notice(Some("v1.2.3".into()));
        assert_eq!(m.row, 1);
        assert_eq!(m.home_name(m.row), "Search");
        m.row = m.home_index("Settings");
        m.press(ENTER);
        assert_eq!(m.page, crate::tabs::settings::SETTINGS_PAGE);
        m.press(crate::keys::BACK);
        assert_eq!(m.page, crate::menu::HOME_PAGE);
        assert_eq!(m.home_name(m.row), "Settings");
        m.row = 1;
        m.press(DOWN);
        assert_eq!(m.home_name(m.row), "Favorites");
        assert_eq!(m.home_name(0), UPDATE_LABEL);
    }
}
