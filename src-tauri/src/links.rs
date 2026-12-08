//! Link reader.
//!
//! When a message contains a web link, the app reads the page itself and adds a short summary of
//! the relevant part to the message before the AI sees it.
//!
//! Why the app does this instead of leaving it to the AI: catalogue pages often keep their content
//! in embedded data (a `<script type="application/json">` block that only a browser turns into a
//! page). The AIs' own web tools see such a page as empty, and downloading it raw can cost several
//! hundred thousand tokens. Here the student's own words pick the matching entries ("Pocket
//! Jarvis"), entries they refer to are followed (the GitHub projects of a stack), and the result is
//! held to a fixed budget of a few thousand tokens per link. The full data is saved in the project
//! as one entry per line, so the AI can search it without downloading anything again.
use crate::netenv::ChildEnv;
use serde_json::{Map, Value};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::Duration,
};

/// Starts the part of a message that the app added. The chat shows it folded away.
pub const MARKER: &str = "[Web page details added by RustPortableHarness]";
/// Starts the conversation so far, added to the first message after switching accounts.
pub const CARRY_MARKER: &str = "[Earlier conversation, carried over by RustPortableHarness]";
pub const MAX_LINKS: usize = 3;
const MAX_BYTES: u64 = 8 * 1024 * 1024;
/// Characters of summary per link (about 3,000 tokens) and per part of it.
const PER_LINK: usize = 12_000;
const PER_ENTRY: usize = 4_500;
const PER_RELATED: usize = 1_000;
const FULL_ENTRIES: usize = 4;
const MAX_RELATED: usize = 8;
const PAGE_TEXT: usize = 6_000;
const CACHE_SECS: u64 = 600;

/// Sites the AI handles better itself (it clones repositories with git).
const CODE_HOSTS: [&str; 6] = [
    "github.com",
    "gist.github.com",
    "raw.githubusercontent.com",
    "gitlab.com",
    "bitbucket.org",
    "huggingface.co",
];

fn readable_host(url: &url::Url) -> bool {
    if !matches!(url.scheme(), "http" | "https") {
        return false;
    }
    let Some(host) = url.host_str().map(|h| h.trim_start_matches("www.").to_ascii_lowercase()) else {
        return false;
    };
    if CODE_HOSTS.contains(&host.as_str())
        || host == "localhost"
        || !host.contains('.')
        || [".local", ".localhost", ".test", ".internal", ".lan"].iter().any(|s| host.ends_with(s))
    {
        return false;
    }
    // Never read addresses on this computer or the school's own network.
    match url.host() {
        Some(url::Host::Ipv4(ip)) => {
            !(ip.is_loopback() || ip.is_private() || ip.is_link_local() || ip.is_unspecified() || ip.is_broadcast())
        }
        Some(url::Host::Ipv6(_)) => false,
        _ => true,
    }
}

/// The web pages named in a message, in order, at most [`MAX_LINKS`].
pub fn find_links(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    if text.contains(MARKER) {
        return out;
    }
    let mut rest = text;
    while let Some(at) = rest.find("http") {
        let tail = &rest[at..];
        rest = &rest[at + 4..];
        if !(tail.starts_with("http://") || tail.starts_with("https://")) {
            continue;
        }
        let raw: String = tail
            .chars()
            .take_while(|c| !c.is_whitespace() && !c.is_control() && !['<', '>', '"', '\'', '`'].contains(c))
            .take(2000)
            .collect();
        let trimmed = raw.trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '}', '*', '_']);
        let Ok(url) = url::Url::parse(trimmed) else {
            continue;
        };
        if readable_host(&url) && !out.iter().any(|u| u == url.as_str()) {
            out.push(url.to_string());
            if out.len() == MAX_LINKS {
                break;
            }
        }
    }
    out
}

fn hidden(cmd: &mut tokio::process::Command) {
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    #[cfg(not(windows))]
    let _ = cmd;
}

fn short_hash(text: &str) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(&Sha256::digest(text.as_bytes())[..8])
}

/// Downloads a page with the system's curl (it follows the proxy the app passes and trusts the
/// Windows certificate store, so it works behind school HTTPS inspection). A copy is kept for a
/// few minutes so follow-up questions about the same page do not download it again.
pub async fn fetch(url: &str, net: &ChildEnv, cache: &Path) -> Result<String, String> {
    std::fs::create_dir_all(cache).map_err(|e| e.to_string())?;
    let file = cache.join(format!("{}.page", short_hash(url)));
    let fresh = std::fs::metadata(&file)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .map(|age| age.as_secs() < CACHE_SECS)
        .unwrap_or(false);
    if !fresh {
        let curl = crate::tools::system_program("curl").ok_or("the system's curl program is missing")?;
        let part = cache.join(format!("{}.part", short_hash(url)));
        let _ = std::fs::remove_file(&part);
        let mut cmd = tokio::process::Command::new(curl);
        if cfg!(windows) {
            cmd.arg("--ssl-revoke-best-effort");
        }
        cmd.args(["-fL", "--max-redirs", "5", "--proto", "=http,https", "--connect-timeout", "10", "--max-time", "25"])
            .args(["--max-filesize", &MAX_BYTES.to_string()])
            .args(["-A", "Mozilla/5.0 (compatible; RustPortableHarness link reader)"])
            .args(["-H", "Accept: text/html,application/json;q=0.9,text/plain;q=0.8"])
            .args(["-sS", "-o"])
            .arg(&part)
            .arg(url)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        net.apply(&mut cmd);
        hidden(&mut cmd);
        let out = tokio::time::timeout(Duration::from_secs(35), cmd.output())
            .await
            .map_err(|_| "the page took too long to answer".to_string())?
            .map_err(|e| format!("could not start the download ({e})"))?;
        if !out.status.success() {
            let _ = std::fs::remove_file(&part);
            return Err(match out.status.code() {
                Some(6) => "the address could not be found (no internet, or the school network blocks it)".into(),
                Some(7) => "could not connect (no internet, firewall or proxy)".into(),
                Some(22) => "the site refused the request".into(),
                Some(28) => "the page took too long to answer".into(),
                Some(35) | Some(60) => "the secure connection failed (school HTTPS inspection or a wrong PC clock)".into(),
                Some(63) => "the page is larger than 8 MB".into(),
                _ => "the page could not be downloaded".to_string(),
            });
        }
        let _ = std::fs::remove_file(&file);
        std::fs::rename(&part, &file).map_err(|e| e.to_string())?;
    }
    let bytes = std::fs::read(&file).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("the page is larger than 8 MB".into());
    }
    if bytes.iter().take(4096).any(|b| *b == 0) {
        return Err("the link is a file, not a web page".into());
    }
    Ok(String::from_utf8_lossy(&bytes).to_string())
}

// ---------------------------------------------------------------------------------------------
// HTML

/// Attributes and content of every `<script>` block.
fn scripts(html: &str) -> Vec<(&str, &str)> {
    let low = html.to_ascii_lowercase();
    let mut out = vec![];
    let mut i = 0;
    while let Some(p) = low[i..].find("<script") {
        let start = i + p;
        let Some(gt) = low[start..].find('>').map(|g| g + start) else {
            break;
        };
        let end = low[gt..].find("</script").map(|e| e + gt).unwrap_or(html.len());
        out.push((&html[start + 7..gt], &html[gt + 1..end]));
        i = end;
    }
    out
}

fn decode_entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest[..rest.len().min(12)].find(';');
        let replaced = end.and_then(|e| {
            let name = &rest[1..e];
            let c = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                "middot" => Some('·'),
                "hellip" => Some('…'),
                "mdash" => Some('—'),
                "ndash" => Some('–'),
                "rarr" => Some('→'),
                _ => name
                    .strip_prefix("#x")
                    .or_else(|| name.strip_prefix("#X"))
                    .and_then(|h| u32::from_str_radix(h, 16).ok())
                    .or_else(|| name.strip_prefix('#').and_then(|d| d.parse().ok()))
                    .and_then(char::from_u32),
            };
            c.map(|c| (c, e + 1))
        });
        match replaced {
            Some((c, used)) => {
                out.push(c);
                rest = &rest[used..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn tag_text(html: &str, tag: &str) -> Option<String> {
    let low = html.to_ascii_lowercase();
    let start = low.find(&format!("<{tag}"))?;
    let gt = low[start..].find('>')? + start;
    let end = low[gt..].find(&format!("</{tag}"))? + gt;
    let text = decode_entities(html[gt + 1..end].trim());
    (!text.is_empty()).then_some(text)
}

/// The words a person would read on the page: no scripts, styles or tags.
fn visible_text(html: &str) -> String {
    const DROP: [&str; 6] = ["script", "style", "noscript", "svg", "template", "head"];
    const BLOCK: [&str; 22] = [
        "p", "div", "br", "li", "tr", "h1", "h2", "h3", "h4", "h5", "h6", "section", "article", "header", "footer",
        "ul", "ol", "table", "nav", "main", "aside", "option",
    ];
    let low = html.to_ascii_lowercase();
    let mut out = String::new();
    let mut i = 0;
    while i < html.len() {
        let Some(lt) = low[i..].find('<').map(|p| p + i) else {
            out.push_str(&html[i..]);
            break;
        };
        out.push_str(&html[i..lt]);
        if low[lt..].starts_with("<!--") {
            i = low[lt..].find("-->").map(|e| lt + e + 3).unwrap_or(html.len());
            continue;
        }
        let name: String = low[lt + 1..]
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect();
        let closing = low[lt + 1..].starts_with('/');
        let gt = low[lt..].find('>').map(|g| g + lt).unwrap_or(html.len() - 1);
        if !closing && DROP.contains(&name.as_str()) {
            let close = format!("</{name}");
            i = low[gt..]
                .find(&close)
                .map(|e| gt + e)
                .and_then(|e| low[e..].find('>').map(|g| e + g + 1))
                .unwrap_or(html.len());
            continue;
        }
        out.push(if BLOCK.contains(&name.as_str()) { '\n' } else { ' ' });
        i = gt + 1;
    }
    let text = decode_entities(&out);
    let mut lines: Vec<String> = vec![];
    for line in text.lines() {
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if !line.is_empty() && lines.last() != Some(&line) {
            lines.push(line);
        }
    }
    lines.join("\n")
}

/// Links on the page, repositories and model pages first.
fn page_links(html: &str, base: &url::Url) -> Vec<String> {
    let low = html.to_ascii_lowercase();
    let mut found: Vec<String> = vec![];
    let mut i = 0;
    while let Some(p) = low[i..].find("href=") {
        let at = i + p + 5;
        i = at;
        let Some(quote) = html[at..].chars().next().filter(|c| *c == '"' || *c == '\'') else {
            continue;
        };
        let Some(end) = html[at + 1..].find(quote) else {
            continue;
        };
        let raw = decode_entities(&html[at + 1..at + 1 + end]);
        if let Ok(url) = base.join(raw.trim()) {
            if matches!(url.scheme(), "http" | "https") && url.host_str() != base.host_str() {
                let s = url.to_string();
                if !found.contains(&s) {
                    found.push(s);
                }
            }
        }
        if found.len() > 400 {
            break;
        }
    }
    let code = |u: &String| CODE_HOSTS.iter().any(|h| u.contains(h));
    let mut out: Vec<String> = found.iter().filter(|u| code(u)).cloned().collect();
    out.extend(found.iter().filter(|u| !code(u)).cloned());
    out.truncate(25);
    out
}

// ---------------------------------------------------------------------------------------------
// Embedded data

/// A list of similar entries found in a page's data, for example "projects" or "stacks".
struct Collection<'a> {
    path: String,
    items: Vec<&'a Value>,
}

fn label(v: &Value) -> Option<&str> {
    ["name", "title", "label", "headline"]
        .iter()
        .find_map(|k| v.get(*k).and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn collections<'a>(v: &'a Value, path: &str, depth: usize, out: &mut Vec<Collection<'a>>) {
    match v {
        Value::Array(a) => {
            let named = a.iter().filter(|x| x.is_object() && label(x).is_some()).count();
            if a.len() >= 2 && named * 10 >= a.len() * 6 {
                out.push(Collection {
                    path: if path.is_empty() { "entries".into() } else { path.into() },
                    items: a.iter().filter(|x| x.is_object() && label(x).is_some()).collect(),
                });
            } else if depth < 5 {
                for x in a.iter().filter(|x| x.is_object()).take(50) {
                    collections(x, path, depth + 1, out);
                }
            }
        }
        Value::Object(o) if depth < 5 => {
            for (k, x) in o {
                let p = if path.is_empty() { k.clone() } else { format!("{path}.{k}") };
                collections(x, &p, depth + 1, out);
            }
        }
        _ => {}
    }
}

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 2)
        .map(|w| w.to_lowercase())
        .collect()
}

const STOP: &[&str] = &[
    "the", "and", "for", "this", "that", "these", "those", "with", "from", "page", "web", "webpage", "website",
    "site", "link", "url", "here", "there", "want", "wants", "can", "could", "would", "should", "will", "you",
    "your", "please", "make", "build", "create", "made", "project", "projects", "one", "our", "ours", "are", "have",
    "has", "let", "lets", "how", "what", "which", "right", "check", "out", "pull", "down", "into", "called", "named",
    "using", "use", "get", "got", "start", "try", "like", "its", "them", "they", "all", "any", "some", "also", "just",
    "about", "then", "than", "mine", "we", "to", "do", "does", "doing", "on", "in", "of", "an", "it", "is", "me",
    "my", "hey", "hi", "hello", "okay", "ok", "so", "at", "be", "by", "or", "as", "up", "if", "no", "not", "yes",
    "us", "go", "see", "look", "find", "show", "tell", "need", "needs", "thing", "things", "stuff", "work", "works",
    "run", "runs", "running", "locally", "local", "computer", "together", "combine", "combined", "set", "setup",
    "install", "download", "github", "repo", "repos", "repository", "app", "application", "program", "code",
    "http", "https", "www", "com", "new", "now", "was", "were", "been", "but", "who", "why", "when", "where",
];

/// The words of a message that can pick an entry: no links, no filler words.
fn query_terms(prompt: &str) -> Vec<String> {
    let text: String = prompt
        .split_whitespace()
        .filter(|w| !w.contains("://"))
        .collect::<Vec<_>>()
        .join(" ");
    let mut out: Vec<String> = vec![];
    for w in words(&text) {
        if !STOP.contains(&w.as_str()) && !out.contains(&w) {
            out.push(w);
        }
    }
    out.truncate(24);
    out
}

struct Entry<'a> {
    list: &'a str,
    value: &'a Value,
    name: &'a str,
    name_words: Vec<String>,
    body_words: HashSet<String>,
}

/// Entries that the message's words point at, best first, each with a score.
fn rank<'a, 'b>(entries: &'b [Entry<'a>], terms: &[String]) -> Vec<(f64, &'b Entry<'a>)> {
    if terms.is_empty() || entries.is_empty() {
        return vec![];
    }
    let n = entries.len() as f64;
    let mut name_df: HashMap<&str, f64> = HashMap::new();
    let mut body_df: HashMap<&str, f64> = HashMap::new();
    for t in terms {
        name_df.insert(t, entries.iter().filter(|e| e.name_words.contains(t)).count() as f64);
        body_df.insert(t, entries.iter().filter(|e| e.body_words.contains(t)).count() as f64);
    }
    let idf = |df: f64| (1.0 + n / (1.0 + df)).ln();
    let mut scored: Vec<(f64, &Entry)> = vec![];
    for e in entries {
        let mut score = 0.0;
        let mut name_hits = 0;
        for t in terms {
            if e.name_words.contains(t) {
                score += 3.0 * idf(name_df[t.as_str()]);
                name_hits += 1;
            } else if e.body_words.contains(t) {
                score += 0.4 * idf(body_df[t.as_str()]);
            }
        }
        if name_hits == 0 {
            continue;
        }
        // Words that sit side by side in both the message and the name ("pocket jarvis").
        let name = e.name_words.join(" ");
        for pair in terms.windows(2) {
            if format!(" {name} ").contains(&format!(" {} {} ", pair[0], pair[1])) {
                score += 6.0;
            }
        }
        scored.push((score, e));
    }
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    scored
}

fn empty(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::String(s) => s.trim().is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        _ => false,
    }
}

fn clip(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let cut: String = text.chars().take(limit).collect();
    format!("{}…", cut.trim_end())
}

fn scalar(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(clip(&s.split_whitespace().collect::<Vec<_>>().join(" "), 500)),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn flat(v: &Value) -> bool {
    v.as_object()
        .map(|o| {
            o.values().all(|x| {
                scalar(x).is_some() || x.is_null() || x.as_array().map(|a| a.iter().all(|y| scalar(y).is_some())).unwrap_or(false)
            })
        })
        .unwrap_or(false)
}

/// Writes data as short `key: value` lines, the cheapest form for an AI to read.
fn render(v: &Value, indent: usize, out: &mut String) {
    let pad = "  ".repeat(indent);
    let Some(o) = v.as_object() else {
        if let Some(s) = scalar(v) {
            out.push_str(&format!("{pad}{s}\n"));
        }
        return;
    };
    for (k, x) in o.iter().filter(|(_, x)| !empty(x)) {
        if let Some(s) = scalar(x) {
            out.push_str(&format!("{pad}{k}: {s}\n"));
        } else if let Some(a) = x.as_array() {
            if a.iter().all(|y| scalar(y).is_some()) {
                let joined = a.iter().filter_map(scalar).collect::<Vec<_>>().join(", ");
                out.push_str(&format!("{pad}{k}: {}\n", clip(&joined, 700)));
            } else {
                out.push_str(&format!("{pad}{k}:\n"));
                for y in a.iter().filter(|y| !empty(y)).take(40) {
                    if flat(y) {
                        let line = y
                            .as_object()
                            .unwrap()
                            .iter()
                            .filter(|(_, z)| !empty(z))
                            .map(|(k2, z)| match z.as_array() {
                                Some(list) => format!("{k2}: {}", list.iter().filter_map(scalar).collect::<Vec<_>>().join(", ")),
                                None => format!("{k2}: {}", scalar(z).unwrap_or_default()),
                            })
                            .collect::<Vec<_>>()
                            .join("; ");
                        out.push_str(&format!("{pad}  - {}\n", clip(&line, 900)));
                    } else {
                        out.push_str(&format!("{pad}  -\n"));
                        render(y, indent + 2, out);
                    }
                }
            }
        } else {
            out.push_str(&format!("{pad}{k}:\n"));
            render(x, indent + 1, out);
        }
    }
}

/// The few facts needed to fetch and judge a related entry (where the code is, licence, hardware).
fn render_brief(v: &Value) -> String {
    const KEEP: [&str; 22] = [
        "category", "summary", "description", "subtitle", "github", "repo", "repository", "url", "homepage",
        "website", "weights", "links", "code_status", "code_license", "license", "weight_status", "weight_license",
        "api", "hardware", "requirements", "install", "tags",
    ];
    let mut picked = Map::new();
    if let Some(o) = v.as_object() {
        for k in KEEP {
            if let Some(x) = o.get(k).filter(|x| !empty(x)) {
                // Of nested details (hardware evidence and the like) only the plain facts are kept.
                let x = match x.as_object() {
                    Some(inner) => Value::Object(inner.iter().filter(|(_, y)| scalar(y).is_some()).map(|(a, b)| (a.clone(), b.clone())).collect()),
                    None => x.clone(),
                };
                picked.insert(k.to_string(), x);
            }
        }
    }
    let mut out = String::new();
    // Map sorts keys; write the summary first because it matters most when space runs out.
    for first in ["summary", "description", "subtitle", "github", "repo", "repository"] {
        if let Some(x) = picked.remove(first) {
            let mut one = Map::new();
            one.insert(first.to_string(), x);
            render(&Value::Object(one), 1, &mut out);
        }
    }
    render(&Value::Object(picked), 1, &mut out);
    clip(&out, PER_RELATED)
}

/// Ids of other entries that this entry points at (for example a stack's `project_id`s).
fn references<'a>(v: &'a Value, out: &mut Vec<&'a str>) {
    match v {
        Value::Object(o) => {
            for (k, x) in o {
                let key = k.to_ascii_lowercase();
                match x {
                    Value::String(s) if key.ends_with("_id") || key.ends_with("id") && key != "id" => out.push(s),
                    Value::Array(a) if key.ends_with("_ids") || key.ends_with("ids") => {
                        out.extend(a.iter().filter_map(Value::as_str))
                    }
                    _ => references(x, out),
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|x| references(x, out)),
        _ => {}
    }
}

fn data_blocks(body: &str) -> Vec<Value> {
    let trimmed = body.trim_start();
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
            return vec![v];
        }
    }
    scripts(body)
        .into_iter()
        .filter(|(attrs, content)| {
            let a = attrs.to_ascii_lowercase();
            content.len() >= 200
                && (a.contains("application/json")
                    || a.contains("application/ld+json")
                    || a.contains("__next_data__")
                    || a.contains("__nuxt_data__"))
        })
        .filter_map(|(_, content)| serde_json::from_str::<Value>(content.trim()).ok())
        .collect()
}

pub struct Digest {
    /// The summary added to the message.
    pub text: String,
    /// Every entry of the page's data, one JSON object per line, when the page has data.
    pub data: Option<String>,
    pub entries: usize,
    pub matched: Vec<String>,
}

/// Summarises one downloaded page for the words of one message.
pub fn digest(url: &str, body: &str, prompt: &str) -> Digest {
    let base = url::Url::parse(url).ok();
    let title = tag_text(body, "title").unwrap_or_default();
    let mut text = format!("## {}\n", if title.is_empty() { url.to_string() } else { format!("{} ({url})", clip(&title, 160)) });
    let blocks = data_blocks(body);
    let mut lists: Vec<Collection> = vec![];
    for b in &blocks {
        collections(b, "", 0, &mut lists);
    }
    lists.retain(|c| !c.items.is_empty());
    if lists.is_empty() {
        // An ordinary page: its readable words and the links it points to.
        let words = visible_text(body);
        if words.trim().is_empty() {
            text.push_str("The page has no readable text without a browser.\n");
        } else {
            text.push_str(&clip(&words, PAGE_TEXT));
            text.push('\n');
        }
        if let Some(base) = &base {
            let links = page_links(body, base);
            if !links.is_empty() {
                text.push_str("\nLinks on the page:\n");
                for l in links {
                    text.push_str(&format!("- {l}\n"));
                }
            }
        }
        return Digest { text: clip(&text, PER_LINK), data: None, entries: 0, matched: vec![] };
    }

    let entries: Vec<Entry> = lists
        .iter()
        .flat_map(|c| {
            c.items.iter().map(move |v| {
                let name = label(v).unwrap_or("");
                let id = v.get("id").and_then(Value::as_str).unwrap_or("");
                Entry {
                    list: c.path.as_str(),
                    value: v,
                    name,
                    name_words: words(&format!("{name} {id}")),
                    body_words: words(&v.to_string()).into_iter().collect(),
                }
            })
        })
        .collect();
    let by_id: HashMap<&str, &Entry> = entries
        .iter()
        .filter_map(|e| e.value.get("id").and_then(Value::as_str).map(|id| (id, e)))
        .collect();
    let counts = lists
        .iter()
        .map(|c| format!("{} {}", c.items.len(), c.path))
        .collect::<Vec<_>>()
        .join(", ");
    text.push_str(&format!(
        "This page is a catalogue that a browser builds from data inside it ({counts}).\n"
    ));

    let ranked = rank(&entries, &query_terms(prompt));
    let best = ranked.first().map(|r| r.0).unwrap_or(0.0);
    let full: Vec<&Entry> = ranked
        .iter()
        .filter(|(score, _)| *score >= best * 0.6)
        .take(FULL_ENTRIES)
        .map(|r| r.1)
        .collect();
    let mut matched = vec![];
    if full.is_empty() {
        text.push_str("No entry name matched the words of the message. Ask which entry is meant, or pick from these names:\n");
        let room = (PER_LINK - 1500) / lists.len().max(1);
        for c in &lists {
            let names = c.items.iter().filter_map(|v| label(v)).collect::<Vec<_>>().join("; ");
            text.push_str(&format!("- {} ({}): {}\n", c.path, c.items.len(), clip(&names, room)));
        }
    } else {
        text.push_str("Entries matching the message:\n");
        let mut related: Vec<&Entry> = vec![];
        for e in &full {
            matched.push(e.name.to_string());
            let mut one = String::new();
            render(e.value, 0, &mut one);
            text.push_str(&format!("\n### {} (from \"{}\")\n{}\n", e.name, e.list, clip(&one, PER_ENTRY)));
            let mut ids = vec![];
            references(e.value, &mut ids);
            for id in ids {
                if let Some(r) = by_id.get(id) {
                    let known = |x: &&Entry| std::ptr::eq(x.value, r.value);
                    if !full.iter().any(|x| known(x)) && !related.iter().any(|x| known(x)) {
                        related.push(r);
                    }
                }
            }
        }
        if !related.is_empty() {
            text.push_str("\n### Entries those refer to\n");
            for r in related.iter().take(MAX_RELATED) {
                text.push_str(&format!("- {} (from \"{}\")\n{}\n", r.name, r.list, render_brief(r.value)));
            }
        }
        let others: Vec<&str> = ranked
            .iter()
            .map(|r| r.1)
            .filter(|e| !full.iter().any(|x| std::ptr::eq(x.value, e.value)))
            .take(8)
            .map(|e| e.name)
            .collect();
        if !others.is_empty() {
            text.push_str(&format!("\nOther entries with similar names: {}\n", others.join("; ")));
        }
    }

    let mut data = String::new();
    for e in &entries {
        let mut o = e.value.as_object().cloned().unwrap_or_default();
        o.insert("_list".into(), Value::String(e.list.to_string()));
        data.push_str(&Value::Object(o).to_string());
        data.push('\n');
    }
    Digest { text: clip(&text, PER_LINK), data: Some(data), entries: entries.len(), matched }
}

/// A short file name for a page's saved data: `vai.tools-aisearch`.
fn slug(url: &str) -> String {
    let Ok(u) = url::Url::parse(url) else {
        return short_hash(url);
    };
    let raw = format!("{}{}", u.host_str().unwrap_or("page").trim_start_matches("www."), u.path());
    let mut s: String = raw
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '.' { c.to_ascii_lowercase() } else { '-' })
        .collect();
    while s.contains("--") {
        s = s.replace("--", "-");
    }
    let s = s.trim_matches(['-', '.']).chars().take(60).collect::<String>();
    if s.is_empty() { short_hash(url) } else { s }
}

/// What the link reader did for one link, for the activity panel.
#[derive(Clone, Debug)]
pub struct Note {
    pub url: String,
    pub ok: bool,
    pub summary: String,
}

/// Reads the pages named in a message and returns the message with their details added.
/// A page that cannot be read is skipped; the message is still sent.
pub async fn augment(text: &str, project: &Path, net: &ChildEnv, cache: &Path) -> (String, Vec<Note>) {
    let links = find_links(text);
    if links.is_empty() {
        return (text.to_string(), vec![]);
    }
    let pages = futures_util::future::join_all(links.iter().map(|u| fetch(u, net, cache))).await;
    let mut notes = vec![];
    let mut added = String::new();
    let mut repos = false;
    for (url, page) in links.iter().zip(pages) {
        let body = match page {
            Ok(b) => b,
            Err(e) => {
                notes.push(Note { url: url.clone(), ok: false, summary: format!("Could not read the page: {e}.") });
                continue;
            }
        };
        let (u, b, p) = (url.clone(), body, text.to_string());
        let Ok(d) = tokio::task::spawn_blocking(move || digest(&u, &b, &p)).await else {
            continue;
        };
        added.push('\n');
        added.push_str(&d.text);
        let mut summary = if d.entries == 0 {
            "Read the page text.".to_string()
        } else if d.matched.is_empty() {
            format!("Read {} entries; none matched by name.", d.entries)
        } else {
            format!("Read {} entries; matched: {}.", d.entries, d.matched.join(", "))
        };
        if let Some(data) = &d.data {
            if let Some(saved) = save_data(project, url, data) {
                added.push_str(&format!(
                    "The page's full data ({} entries, one JSON object per line) is saved in the project as `{saved}`. Search that file for a name; do not read it whole and do not download the page again.\n",
                    d.entries
                ));
                summary.push_str(&format!(" Saved the data to {saved}."));
            }
        }
        repos |= d.text.contains("github.com/");
        notes.push(Note { url: url.clone(), ok: true, summary });
    }
    if added.is_empty() {
        return (text.to_string(), notes);
    }
    let mut out = format!(
        "{text}\n\n{MARKER}\nThe app already read the linked page for you. Use these details instead of opening the link.\n{added}"
    );
    if repos {
        out.push_str("\nTo build from repositories listed above: check each one's licence and hardware notes against this computer first, clone it with `git clone --depth 1 <url>` into a `repos` folder inside the project, read its README, then make one program in the project folder that ties the parts together. Say what will be downloaded and how large it is before fetching model weights, and finish by telling the student how to run it.\n");
    }
    (out, notes)
}

fn save_data(project: &Path, url: &str, data: &str) -> Option<String> {
    let dir: PathBuf = project.join(".harness").join("links");
    std::fs::create_dir_all(&dir).ok()?;
    // Keeps the saved pages out of the student's Git history.
    let ignore = project.join(".harness").join(".gitignore");
    if !ignore.exists() {
        let _ = std::fs::write(&ignore, "*\n");
    }
    let name = format!("{}.jsonl", slug(url));
    std::fs::write(dir.join(&name), data).ok()?;
    Some(format!(".harness/links/{name}"))
}

/// The part of a message the student typed, without what the app added.
pub fn typed_part(text: &str) -> &str {
    match [text.find(MARKER), text.find(CARRY_MARKER)].into_iter().flatten().min() {
        Some(at) => text[..at].trim_end(),
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"<!doctype html><html><head><title>AI Search &middot; Lab</title><style>.a{color:red}</style></head>
<body><h1>Catalogue</h1><p>Loading…</p>
<script id="payload" type="application/json">{"built":"2026-12-08","projects":[
 {"id":"aaa111","name":"Whistle","category":"Speech & audio","summary":"Tiny speech to text for phones and laptops.","github":"https://github.com/cactus-compute/cactus","weights":["https://huggingface.co/Cactus-Compute/whistle"],"code_license":"Apache-2.0","hardware":{"min_ram_gb":1,"cpu":true},"transcript":"TRANSCRIPT","stars":null},
 {"id":"bbb222","name":"Needle","category":"Agents & coding","summary":"Tool calling model.","github":"https://github.com/cactus-compute/needle","code_license":"MIT"},
 {"id":"ccc333","name":"Pocket Planner","category":"Agents & coding","summary":"A calendar helper with a jarvis style voice.","github":"https://github.com/example/planner"},
 {"id":"ddd444","name":"BEN3","category":"Images & editing","summary":"Background removal.","github":"https://github.com/PramaLLC/BEN"}],
"stacks":[
 {"id":"pocket-jarvis-cpu","title":"Zero-GPU 'Pocket Jarvis' Voice Assistant","difficulty":"Beginner","use_cases":["Classroom demo"],"components":[
   {"role":"Ears","name":"Whistle","project_id":"aaa111","est_gb":0.3,"github":"https://github.com/cactus-compute/cactus"},
   {"role":"Brain","name":"Needle","project_id":"bbb222","est_gb":0.5}]},
 {"id":"high-end-jarvis-24gb","title":"High-End Full-Duplex Jarvis Workstation","components":[{"role":"Brain","name":"Big","project_id":"zzz"}]}]}</script>
<script>const DATA = JSON.parse(document.getElementById('payload').textContent);</script></body></html>"#;

    #[test]
    fn finds_web_pages_but_not_repositories_or_local_addresses() {
        let links = find_links("On this page https://vai.tools/aisearch/, we want Pocket Jarvis (see https://example.org/a?b=1). Not https://github.com/x/y, http://localhost:3000, http://192.168.1.5/x or ftp://x.org");
        assert_eq!(links, vec!["https://vai.tools/aisearch/", "https://example.org/a?b=1"]);
        assert!(find_links(&format!("https://vai.tools/aisearch/ {MARKER}")).is_empty(), "never added twice");
        let many = find_links("https://a.org https://b.org https://c.org https://d.org https://a.org");
        assert_eq!(many.len(), MAX_LINKS);
    }

    #[test]
    fn a_named_entry_is_found_in_embedded_data_with_the_entries_it_refers_to() {
        let d = digest("https://vai.tools/aisearch/", PAGE, "hey on this web page https://vai.tools/aisearch/ we want to do this pocket jarvis. can you do it?");
        assert_eq!(d.matched, vec!["Zero-GPU 'Pocket Jarvis' Voice Assistant"], "{}", d.text);
        assert!(d.text.contains("AI Search · Lab"));
        assert!(d.text.contains("4 projects, 2 stacks"));
        assert!(d.text.contains("name: Whistle; project_id: aaa111; role: Ears"));
        // The stack only names its parts; where to get them comes from the projects it points at.
        assert!(d.text.contains("Entries those refer to"));
        assert!(d.text.contains("https://huggingface.co/Cactus-Compute/whistle"));
        assert!(d.text.contains("https://github.com/cactus-compute/needle"));
        assert!(!d.text.contains("TRANSCRIPT"), "related entries stay brief");
        assert!(!d.text.contains("BEN"), "unrelated entries are left out");
        assert!(d.text.contains("High-End Full-Duplex Jarvis Workstation"), "near misses are named");
        let data = d.data.unwrap();
        assert_eq!(data.lines().count(), 6);
        assert!(data.lines().all(|l| serde_json::from_str::<Value>(l).is_ok()));
        assert!(data.contains(r#""_list":"stacks""#));
    }

    #[test]
    fn two_named_entries_are_both_included_and_no_match_lists_the_names() {
        let d = digest("https://x.org/", PAGE, "https://x.org/ combine BEN3 with Whistle");
        assert_eq!(d.matched.len(), 2, "{}", d.text);
        let none = digest("https://x.org/", PAGE, "https://x.org/ what is on this page?");
        assert!(none.matched.is_empty());
        assert!(none.text.contains("Whistle; Needle; Pocket Planner; BEN3"));
    }

    #[test]
    fn an_ordinary_page_gives_its_text_and_links_within_the_budget() {
        let filler = "word ".repeat(20_000);
        let html = format!("<html><head><title>T</title><script>var x = 1 < 2;</script></head><body><h1>Hello &amp; welcome</h1><p>{filler}</p><a href=\"https://github.com/a/b\">repo</a><a href='/local'>x</a></body></html>");
        let d = digest("https://x.org/p", &html, "https://x.org/p");
        assert!(d.text.contains("Hello & welcome"));
        assert!(!d.text.contains("var x"));
        assert!(d.text.chars().count() <= PER_LINK + 1);
        assert!(d.data.is_none());
        let short = digest("https://x.org/p", "<title>T</title><body><p>Hi</p><a href=\"https://github.com/a/b\">repo</a></body>", "");
        assert!(short.text.contains("- https://github.com/a/b"));
    }

    #[test]
    fn helpers() {
        assert_eq!(slug("https://vai.tools/aisearch/"), "vai.tools-aisearch");
        assert_eq!(typed_part(&format!("build it\n\n{MARKER}\nstuff")), "build it");
        assert_eq!(typed_part("plain"), "plain");
        assert_eq!(typed_part(&format!("go on\n\n{CARRY_MARKER}\nYou: hi\n\n{MARKER}\nx")), "go on");
        assert_eq!(decode_entities("a &amp; b &#39;c&#x27; &unknown; &"), "a & b 'c' &unknown; &");
        assert_eq!(query_terms("Hey, can you build the Pocket Jarvis from https://vai.tools/aisearch/ ?"), vec!["pocket", "jarvis"]);
    }

    /// Downloads a real page the way the app does and prints what would be added to the message.
    /// Run with: LINK_TEST_PROMPT="... https://..." cargo test live_page -- --ignored --nocapture
    #[tokio::test]
    #[ignore = "needs the internet"]
    async fn live_page() {
        let prompt = std::env::var("LINK_TEST_PROMPT").unwrap();
        let (project, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let started = std::time::Instant::now();
        let (out, notes) = augment(&prompt, project.path(), &ChildEnv::default(), cache.path()).await;
        println!("{out}
--- {} chars in {:?}; notes: {notes:?}", out.chars().count(), started.elapsed());
        assert!(notes.iter().all(|n| n.ok), "{notes:?}");
        assert!(out.contains(MARKER));
        let again = std::time::Instant::now();
        augment(&prompt, project.path(), &ChildEnv::default(), cache.path()).await;
        println!("--- second read (from the short-lived copy): {:?}", again.elapsed());
        for f in std::fs::read_dir(project.path().join(".harness").join("links")).unwrap().flatten() {
            println!("--- saved {} ({} bytes)", f.file_name().to_string_lossy(), f.metadata().unwrap().len());
        }
    }

    /// Prints the summary for a saved copy of a real page.
    /// Run with: LINK_TEST_PAGE=<file> LINK_TEST_PROMPT="..." cargo test real_page -- --ignored --nocapture
    #[test]
    #[ignore = "needs LINK_TEST_PAGE pointing at a saved page"]
    fn real_page() {
        let body = std::fs::read_to_string(std::env::var("LINK_TEST_PAGE").unwrap()).unwrap();
        let prompt = std::env::var("LINK_TEST_PROMPT").unwrap_or_else(|_| "on this page we want to do the pocket jarvis".into());
        let d = digest("https://vai.tools/aisearch/", &body, &prompt);
        println!("{}", d.text);
        println!("--- {} chars, {} entries, matched {:?}, data {} bytes", d.text.chars().count(), d.entries, d.matched, d.data.map(|x| x.len()).unwrap_or(0));
    }
}
