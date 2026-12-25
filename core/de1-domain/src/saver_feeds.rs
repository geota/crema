//! The screensaver's headlines (#830, D5): RSS, Atom and JSON Feeds a person
//! adds, and Wikipedia's "In the news". No network here; the shell fetches.
//!
//! **Everything in a reply is untrusted.** Only the feed's title and each item's
//! title, date and link are read. Titles come out as short plain text: no tags, control characters or text
//! direction overrides. A reply over [`SAVER_FEED_REPLY_MAX`], or nested past
//! [`DEPTH_MAX`], is refused. DTDs are skipped: an entity is a standard HTML
//! name for a letter or mark ([`ENTITIES`]), or it stays as it was written.
//!
//! **A feed's link can hold a secret token.** It never goes into a log, a
//! notice, a report or an error: messages and rows name the host at most.
//!
//! **An item's link** is https or it is dropped. A shell opens it in the browser
//! when the person taps it in Recent headlines, never from the saver, and never
//! fetches it.
//!
//! A shell decodes a reply as strict UTF-8 and reports
//! [`SaverFeedProblem::TextFormat`] itself when that fails.

mod entities;

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use self::entities::ENTITIES;
use crate::saver_weather::{bridge, due_ms};
use crate::visualizer_wire::{days_from_civil, format_iso_datetime_ms, parse_iso_datetime_ms};
use crate::widget::ago;

/// The largest reply read, in bytes after decompression.
pub const SAVER_FEED_REPLY_MAX: usize = 1024 * 1024;
/// The feeds a person can add; Wikipedia comes on top.
pub const SAVER_FEEDS_MAX: usize = 5;
/// An item dated this far ahead is taken as just out: clocks differ. Further
/// ahead its date is wrong, and it counts as undated.
const AHEAD_MS: i64 = 60 * 60_000;
/// What Wikipedia's reading is filed under, beside the feeds' own keys (UUIDs).
pub const SAVER_WIKIPEDIA_KEY: &str = "wikipedia";
/// Headlines kept of one feed, and in all.
const ITEMS_MAX: usize = 20;
/// The deepest element read.
const DEPTH_MAX: usize = 64;
/// A headline's and a feed name's length, in characters.
const TITLE_MAX: usize = 140;
const NAME_MAX: usize = 40;
/// The most of one title looked at, in bytes: Wikipedia's carry a lot of markup.
const RAW_TITLE_MAX: usize = 16 * 1024;
/// The longest link taken.
const LINK_MAX: usize = 2000;
/// A feed's headlines hide this long after its last good read.
const KEEP_MS: i64 = 3 * 60 * 60_000;

const WIKIPEDIA_URL: &str = "https://api.wikimedia.org/feed/v1/wikipedia/en/featured";
/// Where a story's article may be.
const WIKIPEDIA_PAGES: &str = "https://en.wikipedia.org/wiki/";
const WIKIPEDIA_NAME: &str = "Wikipedia · In the news";

/// Why a feed can't be added or read.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SaverFeedProblem {
    /// Not a web link.
    BadLink,
    /// The link holds a user name or password.
    Login,
    /// It only answers over http, or sends the reader there.
    HttpOnly,
    /// No network, no answer, or a refusal.
    Unreachable,
    /// Over [`SAVER_FEED_REPLY_MAX`].
    TooLarge,
    /// Not UTF-8.
    TextFormat,
    /// Not RSS, Atom or JSON Feed, or damaged.
    NotAFeed,
}

/// What a pasted link comes to: `url` and `host`, or a `problem`.
#[typeshare]
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaverFeedLink {
    /// Always https. Secret: see the module's note.
    pub url: Option<String>,
    pub host: Option<String>,
    /// It was pasted as `http://`, so a refused https says "http only".
    pub was_http: bool,
    pub problem: Option<SaverFeedProblem>,
}

/// One item of a feed.
#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaverFeedItem {
    pub title: String,
    /// Its page: always https. Untrusted, and perhaps secret, as the feed's own.
    pub link: Option<String>,
    /// When it came out.
    #[typeshare(serialized_as = "Option<I64>")]
    pub at_unix_ms: Option<i64>,
}

/// A feed's reply, read: `name` and `items`, or a `problem`.
#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaverFeedContent {
    /// The feed's own name; empty when it gives none.
    pub name: String,
    /// In the feed's own order, at most 20.
    pub items: Vec<SaverFeedItem>,
    pub problem: Option<SaverFeedProblem>,
}

/// One feed's last good read, as the shell keeps it on the device. It holds
/// no link of the feed's own: `key` is the shell's own id for the feed.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaverFeedReading {
    pub key: String,
    /// The line under its headlines.
    pub source: String,
    pub items: Vec<SaverFeedItem>,
    #[typeshare(serialized_as = "I64")]
    pub at_unix_ms: i64,
}

/// A headline on the card, with its source under it.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaverHeadline {
    pub text: String,
    pub source: String,
}

/// A line of Recent headlines.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaverRecentHeadline {
    pub text: String,
    /// "Coffee notes · your feed · 2 h ago · example.org": the site a tap opens
    /// is always named, as the feed chose it.
    pub detail: String,
    pub link: Option<String>,
}

// ── Links ────────────────────────────────────────────────────────────────

/// A pasted link as the https address to read. `http://`, `feed://` and no
/// scheme at all become https; a link with a login, or anything else, is
/// refused.
#[must_use]
pub fn saver_feed_link(pasted: &str) -> SaverFeedLink {
    match https_link(pasted.trim()) {
        Ok((url, host, was_http)) => SaverFeedLink {
            url: Some(url),
            host: Some(host),
            was_http,
            problem: None,
        },
        Err(problem) => SaverFeedLink {
            url: None,
            host: None,
            was_http: false,
            problem: Some(problem),
        },
    }
}

fn https_link(link: &str) -> Result<(String, String, bool), SaverFeedProblem> {
    let bad = SaverFeedProblem::BadLink;
    let odd = |c: char| c.is_whitespace() || c.is_control() || c == '\\';
    if link.len() > LINK_MAX || link.contains(odd) {
        return Err(bad);
    }
    let link = link.split('#').next().unwrap_or_default();
    let (scheme, rest) = match link.split_once("://") {
        // A "://" later on belongs to the path: "example.org/?u=http://…".
        Some((scheme, rest)) if !scheme.contains(['/', '?', '.']) => {
            (scheme.to_ascii_lowercase(), rest)
        }
        _ => ("https".to_owned(), link),
    };
    if !["https", "http", "feed"].contains(&scheme.as_str()) {
        return Err(bad);
    }
    let end = rest.find(['/', '?']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(end);
    if authority.contains('@') {
        return Err(SaverFeedProblem::Login);
    }
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    };
    let label =
        |l: &str| !l.is_empty() && l.chars().all(|c| c.is_alphanumeric() || "-_".contains(c));
    if !host.trim_end_matches('.').split('.').all(label)
        || port.is_some_and(|p| p.starts_with('+') || p.parse::<u16>().is_err())
    {
        return Err(bad);
    }
    let host = host.to_lowercase();
    // Port 80 is http's own: https is on its usual port instead.
    let port = port.filter(|p| *p != "80").map(|p| format!(":{p}"));
    let path = if path.starts_with('/') {
        path.to_owned()
    } else {
        format!("/{path}")
    };
    let url = format!("https://{host}{}{path}", port.unwrap_or_default());
    Ok((url, host, scheme == "http"))
}

/// An item's link and its host, or `None`: only a whole web address counts.
/// `http://` becomes https, as a pasted one does.
fn item_link(raw: &str) -> Option<(String, String)> {
    let raw = raw.trim();
    let scheme = raw.split_once("://")?.0.to_ascii_lowercase();
    if scheme != "https" && scheme != "http" {
        return None;
    }
    https_link(raw).ok().map(|(url, host, _)| (url, host))
}

// ── Dates ────────────────────────────────────────────────────────────────

/// A feed's date: RSS's "Tue, 22 Dec 2026 10:00:00 +0100", or Atom's and JSON
/// Feed's "2026-12-22T10:00:00Z". A year no feed could have is no date.
fn feed_date(raw: &str) -> Option<i64> {
    let raw = raw.trim();
    if raw.len() > 40 || !raw.is_ascii() {
        return None;
    }
    parse_iso_datetime_ms(raw)
        .or_else(|| rss_date(raw))
        .filter(|at| {
            (days_from_civil(1990, 1, 1)..days_from_civil(2100, 1, 1))
                .contains(&Some(at.div_euclid(DAY_MS)))
        })
}

const DAY_MS: i64 = 86_400_000;

fn rss_date(raw: &str) -> Option<i64> {
    // The weekday is optional, and says nothing new.
    let mut parts = raw.rsplit(',').next()?.split_whitespace();
    let day: i64 = parts.next()?.parse().ok()?;
    let month = parts.next()?.get(..3)?.to_ascii_lowercase();
    let month = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ]
    .iter()
    .position(|m| *m == month)?;
    let year: i64 = parts.next()?.parse().ok()?;
    let year = match year {
        0..50 => year + 2000,
        50..100 => year + 1900,
        _ => year,
    };
    let mut time = parts
        .next()
        .unwrap_or("0:0")
        .split(':')
        .map(str::parse::<i64>);
    let hours = time.next()?.ok()?;
    let mins = time.next()?.ok()?;
    let secs = time.next().unwrap_or(Ok(0)).ok()?;
    if !(1..=31).contains(&day)
        || !(0..10_000).contains(&year)
        || !(0..24).contains(&hours)
        || !(0..60).contains(&mins)
        || !(0..=60).contains(&secs)
    {
        return None;
    }
    let offset_min = zone_minutes(parts.next().unwrap_or("GMT"))?;
    let days = days_from_civil(year, i64::try_from(month).ok()? + 1, day)?;
    Some(days * DAY_MS + ((hours * 60 + mins - offset_min) * 60 + secs) * 1000)
}

/// RFC 822's zones, in minutes ahead of UTC. A zone not known is no date.
fn zone_minutes(zone: &str) -> Option<i64> {
    if let Some(digits) = zone.strip_prefix(['+', '-']) {
        if digits.len() != 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let ahead = digits[..2].parse::<i64>().ok()? * 60 + digits[2..].parse::<i64>().ok()?;
        return Some(if zone.starts_with('-') { -ahead } else { ahead });
    }
    Some(match zone.to_ascii_uppercase().as_str() {
        "GMT" | "UTC" | "UT" | "Z" => 0,
        "EDT" => -4 * 60,
        "EST" | "CDT" => -5 * 60,
        "CST" | "MDT" => -6 * 60,
        "MST" | "PDT" => -7 * 60,
        "PST" => -8 * 60,
        _ => return None,
    })
}

// ── Replies ──────────────────────────────────────────────────────────────

/// Reads an RSS, Atom or JSON Feed reply.
#[must_use]
pub fn saver_feed(reply: &str) -> SaverFeedContent {
    let read = || {
        if reply.len() > SAVER_FEED_REPLY_MAX {
            return Err(SaverFeedProblem::TooLarge);
        }
        // UTF-16 without its mark: every second byte is NUL.
        if reply.contains('\0') {
            return Err(SaverFeedProblem::TextFormat);
        }
        let reply = reply.trim_start_matches('\u{feff}').trim_start();
        let found = match reply.as_bytes().first() {
            Some(b'{') => json_feed(reply),
            Some(b'<') => xml_feed(reply),
            _ => None,
        };
        found.ok_or(SaverFeedProblem::NotAFeed)
    };
    read().unwrap_or_else(|problem| SaverFeedContent {
        problem: Some(problem),
        ..SaverFeedContent::default()
    })
}

#[derive(Default)]
struct Found {
    name: String,
    items: Vec<SaverFeedItem>,
}

impl Found {
    /// Adds an item. A bad date or link costs it only that.
    fn add(&mut self, raw: &RawItem) {
        let title = plain_text(&raw.title, TITLE_MAX);
        if !title.is_empty() && !self.items.iter().any(|i| i.title == title) {
            self.items.push(SaverFeedItem {
                title,
                link: item_link(&raw.link).map(|(url, _)| url),
                at_unix_ms: feed_date(&raw.published).or_else(|| feed_date(&raw.updated)),
            });
        }
    }

    fn full(&self) -> bool {
        self.items.len() >= ITEMS_MAX
    }

    fn content(self) -> SaverFeedContent {
        SaverFeedContent {
            name: self.name,
            items: self.items,
            problem: None,
        }
    }
}

/// An item as the feed writes it.
#[derive(Default)]
struct RawItem {
    title: String,
    link: String,
    published: String,
    updated: String,
}

#[derive(Deserialize)]
struct JsonFeed {
    version: String,
    title: Option<String>,
    items: Vec<JsonItem>,
}

#[derive(Deserialize)]
struct JsonItem {
    title: Option<String>,
    // Any JSON: a wrong type costs the item only its link or date.
    #[serde(default)]
    url: serde_json::Value,
    #[serde(default)]
    date_published: serde_json::Value,
    #[serde(default)]
    date_modified: serde_json::Value,
}

fn json_feed(reply: &str) -> Option<SaverFeedContent> {
    // serde_json skips the fields not named here without recursion.
    let feed: JsonFeed = serde_json::from_str(reply).ok()?;
    if !feed.version.contains("jsonfeed.org/version/") {
        return None;
    }
    let mut found = Found {
        name: plain_text(feed.title.as_deref().unwrap_or_default(), NAME_MAX),
        ..Found::default()
    };
    let text = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_owned();
    for item in feed.items {
        if found.full() {
            break;
        }
        found.add(&RawItem {
            link: text(&item.url),
            published: text(&item.date_published),
            updated: text(&item.date_modified),
            title: item.title.unwrap_or_default(),
        });
    }
    Some(found.content())
}

/// Where the reader is, one per open element.
#[derive(Clone, Copy, PartialEq)]
enum At {
    /// `rss`, `rdf:RDF` or `feed`. Atom's `feed` holds the name itself.
    Root,
    /// RSS's `channel`.
    Channel,
    Item,
    /// A title directly in the feed or in an item, and any markup inside it.
    Title,
    /// An item's own link or date, as text.
    Link,
    Published,
    Updated,
    Other,
}

impl At {
    fn is_text(self) -> bool {
        matches!(self, At::Title | At::Link | At::Published | At::Updated)
    }
}

/// The element `name` opens inside `parent`. `atom` is the prefix of an Atom
/// feed's own elements ("" or "atom:"), or `None` in RSS.
fn place(parent: At, name: &str, atom: Option<&str>) -> At {
    // Markup inside a title, whatever its name.
    if parent == At::Title {
        return At::Title;
    }
    let Some(prefix) = atom else {
        return match (parent, name) {
            (At::Root, "channel") => At::Channel,
            // RSS 1.0 keeps its items beside the channel.
            (At::Root | At::Channel, "item") => At::Item,
            (At::Channel | At::Item, "title") => At::Title,
            (At::Item, "link") => At::Link,
            (At::Item, "pubDate" | "dc:date") => At::Published,
            _ => At::Other,
        };
    };
    match (parent, name.strip_prefix(prefix)) {
        (At::Root, Some("entry")) => At::Item,
        (At::Root | At::Item, Some("title")) => At::Title,
        (At::Item, Some("published")) => At::Published,
        (At::Item, Some("updated")) => At::Updated,
        // Its address is in an attribute: see [`atom_link`].
        _ => At::Other,
    }
}

/// The address of an Atom entry's own page, from its `link` element.
fn atom_link(e: &BytesStart) -> Option<String> {
    let mut href = None;
    // No check for repeats: on hostile input it takes square time.
    for attribute in e.attributes().with_checks(false).flatten() {
        match attribute.key.as_ref() {
            "href" => href = Some(with_entities(&attribute.value)),
            // "self", "replies", "enclosure": not the page.
            "rel" if &*attribute.value != "alternate" => return None,
            _ => {}
        }
    }
    href
}

fn xml_feed(reply: &str) -> Option<SaverFeedContent> {
    let mut reader = Reader::from_str(reply);
    // "Fish & chips": common in real feeds, and harmless as text.
    reader.config_mut().allow_dangling_amp = true;
    reader.config_mut().expand_empty_elements = true;
    let mut found = Found::default();
    let mut open: Vec<At> = Vec::new();
    let mut atom: Option<String> = None;
    let mut item = RawItem::default();
    let mut raw = String::new();
    loop {
        match reader.read_event().ok()? {
            Event::Start(e) => {
                let name = e.name();
                let name: &str = name.as_ref();
                let at = match open.last() {
                    Some(parent) => place(*parent, name, atom.as_deref()),
                    // One root only: anything else is a page, not a feed.
                    None if name == "rss" || name == "rdf:RDF" => At::Root,
                    None => {
                        let prefix = name.strip_suffix("feed")?;
                        if !prefix.is_empty() && !prefix.ends_with(':') {
                            return None;
                        }
                        atom = Some(prefix.to_owned());
                        At::Root
                    }
                };
                if at == At::Item {
                    item = RawItem::default();
                }
                if at.is_text() && open.last() != Some(&At::Title) {
                    raw.clear();
                }
                if open.last() == Some(&At::Item)
                    && item.link.is_empty()
                    && atom.as_deref().and_then(|p| name.strip_prefix(p)) == Some("link")
                {
                    item.link = atom_link(&e).unwrap_or_default();
                }
                open.push(at);
                if open.len() > DEPTH_MAX {
                    return None;
                }
            }
            Event::End(_) => {
                let closed = open.pop();
                let inside = open.last();
                match closed {
                    Some(At::Title) if inside == Some(&At::Title) => {}
                    Some(At::Title) if inside == Some(&At::Item) => item.title.clone_from(&raw),
                    Some(At::Title) => found.name = plain_text(&raw, NAME_MAX),
                    Some(At::Link) => item.link.clone_from(&raw),
                    Some(At::Published) => item.published.clone_from(&raw),
                    Some(At::Updated) => item.updated.clone_from(&raw),
                    Some(At::Item) => found.add(&item),
                    _ => {}
                }
                // RSS 1.0 and Atom name the feed before its items.
                if found.full() || open.is_empty() {
                    return Some(found.content());
                }
            }
            Event::Text(e) if open.last().is_some_and(|at| at.is_text()) => push_raw(&mut raw, &e),
            Event::CData(e) if open.last().is_some_and(|at| at.is_text()) => push_raw(&mut raw, &e),
            Event::GeneralRef(e) if open.last().is_some_and(|at| at.is_text()) => {
                push_entity(&mut raw, &e, push_raw);
            }
            // Cut off before its root closed.
            Event::Eof => return None,
            // DTDs, comments and declarations say nothing here.
            _ => {}
        }
    }
}

fn push_raw(raw: &mut String, text: &str) {
    if raw.len() + text.len() <= RAW_TITLE_MAX {
        raw.push_str(text);
    } else if raw.len() < RAW_TITLE_MAX {
        raw.extend(text.chars().take((RAW_TITLE_MAX - raw.len()) / 4));
        // No more: what follows would join up with the cut.
        raw.push_str(&" ".repeat(RAW_TITLE_MAX.saturating_sub(raw.len())));
    }
}

#[derive(Deserialize)]
struct Wikipedia {
    /// Absent on a day with none, and in any page but today's.
    #[serde(default)]
    news: Vec<WikipediaNews>,
}

#[derive(Deserialize)]
struct WikipediaNews {
    story: String,
    /// The story's own article first, then the others it names.
    #[serde(default)]
    links: serde_json::Value,
}

/// Today's page, by UTC: earlier pages carry no news.
#[must_use]
pub fn saver_wikipedia_url(now_unix_ms: i64) -> String {
    let iso = format_iso_datetime_ms(now_unix_ms);
    let day = iso.split('T').next().unwrap_or_default();
    format!("{WIKIPEDIA_URL}/{}", day.replace('-', "/"))
}

/// Reads Wikipedia's reply. A day with no news is an empty read, not a problem.
#[must_use]
pub fn saver_wikipedia(reply: &str) -> SaverFeedContent {
    let problem = |problem| SaverFeedContent {
        problem: Some(problem),
        ..SaverFeedContent::default()
    };
    if reply.len() > SAVER_FEED_REPLY_MAX {
        return problem(SaverFeedProblem::TooLarge);
    }
    let Ok(page) = serde_json::from_str::<Wikipedia>(reply) else {
        return problem(SaverFeedProblem::NotAFeed);
    };
    let mut found = Found {
        name: WIKIPEDIA_NAME.to_owned(),
        ..Found::default()
    };
    for news in page.news {
        if found.full() {
            break;
        }
        let story: String = news.story.chars().take(RAW_TITLE_MAX).collect();
        // No picture here: "(pictured)", "(damage pictured)".
        let story = without_tags(&story);
        let link = news.links.pointer("/0/content_urls/desktop/page");
        let link = link.and_then(serde_json::Value::as_str).unwrap_or_default();
        found.add(&RawItem {
            title: without_pictured(&story),
            link: if link.starts_with(WIKIPEDIA_PAGES) {
                link
            } else {
                ""
            }
            .to_owned(),
            ..RawItem::default()
        });
    }
    found.content()
}

fn without_pictured(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('(') {
        out.push_str(before);
        rest = after;
        match after.split_once(')') {
            Some((inside, tail)) if inside.trim_end().ends_with("pictured") => rest = tail,
            _ => out.push('('),
        }
    }
    out + rest
}

// ── Text ─────────────────────────────────────────────────────────────────

/// An entity by name or number, or `None`. Never one a DTD defines.
fn entity(name: &str) -> Option<char> {
    if let Some(number) = name.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16),
            None => number.parse(),
        };
        return code.ok().and_then(char::from_u32);
    }
    ENTITIES
        .binary_search_by_key(&name, |(n, _)| n)
        .ok()
        .map(|i| ENTITIES[i].1)
}

/// Adds an entity's character. A name not known stays as it was written; a
/// number that is no character is nothing.
fn push_entity(out: &mut String, name: &str, push: impl Fn(&mut String, &str)) {
    match entity(name) {
        Some(c) => push(out, c.encode_utf8(&mut [0; 4])),
        None if name.starts_with('#') => {}
        None => push(out, &format!("&{name};")),
    }
}

/// A title as short plain text. Most are HTML inside XML, so tags go first and
/// the entities left after them are read once.
fn plain_text(raw: &str, max: usize) -> String {
    let text = with_entities(&without_tags(raw));
    let mut out = String::new();
    let mut count = 0;
    let mut space = false;
    for c in text.chars() {
        if c.is_whitespace() {
            space = count > 0;
            continue;
        }
        if c.is_control() || is_hidden(c) {
            continue;
        }
        if count + usize::from(space) + 1 > max {
            // Room for the mark: drop back to it.
            while out.chars().count() >= max {
                out.pop();
            }
            return out.trim_end().to_owned() + "…";
        }
        if space {
            out.push(' ');
            count += 1;
            space = false;
        }
        out.push(c);
        count += 1;
    }
    out
}

/// Marks that change how the text around them is drawn, or draw nothing. The
/// joiners some scripts and emoji need stay.
fn is_hidden(c: char) -> bool {
    matches!(
        c,
        '\u{ad}'
            | '\u{61c}'
            | '\u{200b}'
            | '\u{200e}'
            | '\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{feff}'
            | '\u{fff9}'..='\u{fffb}'
            | '\u{e0000}'..='\u{e007f}'
    )
}

/// Text without tags, comments, styles or scripts. A `<` that opens none of
/// them is text ("a < b"); one that never closes takes the rest with it.
fn without_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some((before, after)) = rest.split_once('<') {
        out.push_str(before);
        if let Some(comment) = after.strip_prefix("!--") {
            rest = comment.split_once("-->").map_or("", |(_, r)| r);
            continue;
        }
        if !after.starts_with(|c: char| c.is_ascii_alphabetic() || "/!?".contains(c)) {
            out.push('<');
            rest = after;
            continue;
        }
        let (tag, tail) = after.split_once('>').unwrap_or((after, ""));
        rest = tail;
        let name: String = tag
            .chars()
            .take_while(|c| *c == '/' || c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();
        match name.as_str() {
            "style" | "script" => rest = after_end_tag(rest, &name),
            // A line break is a space; an inline tag is nothing.
            "br" | "p" | "/p" | "div" | "/div" | "li" | "/li" => out.push(' '),
            _ => {}
        }
    }
    out + rest
}

fn after_end_tag<'a>(html: &'a str, name: &str) -> &'a str {
    let mut rest = html;
    while let Some((_, after)) = rest.split_once("</") {
        rest = after;
        if after
            .get(..name.len())
            .is_some_and(|n| n.eq_ignore_ascii_case(name))
        {
            return after.split_once('>').map_or("", |(_, r)| r);
        }
    }
    ""
}

fn with_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('&') {
        out.push_str(before);
        rest = after;
        let end = after
            .bytes()
            .take(12)
            .position(|b| !(b.is_ascii_alphanumeric() || b == b'#'));
        match end {
            Some(end) if end > 0 && after.as_bytes()[end] == b';' => {
                let name = &after[..end];
                push_entity(&mut out, name, |out, text| out.push_str(text));
                rest = &after[end + 1..];
            }
            _ => out.push('&'),
        }
    }
    out + rest
}

// ── On the card and in Settings ──────────────────────────────────────────

/// The headlines to show now: the feeds take turns, so a busy one can't fill
/// the 20, and `rotation` moves on by `count` at a time. A feed whose last
/// good read is over 3 h old, or from the future, is left out.
#[must_use]
pub fn saver_headlines(
    readings: &[SaverFeedReading],
    now_unix_ms: i64,
    rotation: u64,
    count: usize,
) -> Vec<SaverHeadline> {
    let fresh: Vec<&SaverFeedReading> = readings
        .iter()
        .filter(|r| (0..=KEEP_MS).contains(&now_unix_ms.saturating_sub(r.at_unix_ms)))
        .collect();
    let all: Vec<SaverHeadline> = in_turns(&fresh)
        .map(|(r, item)| SaverHeadline {
            text: item.title.clone(),
            source: r.source.clone(),
        })
        .collect();
    if all.is_empty() {
        return all;
    }
    let count = count.min(all.len());
    let pages = all.len().div_ceil(count.max(1)) as u64;
    let start = usize::try_from(rotation % pages).unwrap_or(0) * count;
    // The last page fills up from the first, so the card keeps its height.
    (0..count)
        .map(|i| all[(start + i) % all.len()].clone())
        .collect()
}

/// Each feed's first item, then each one's second, up to 20 in all.
fn in_turns<'a>(
    readings: &'a [&'a SaverFeedReading],
) -> impl Iterator<Item = (&'a SaverFeedReading, &'a SaverFeedItem)> {
    (0..ITEMS_MAX)
        .flat_map(|i| {
            readings
                .iter()
                .filter_map(move |r| Some((*r, r.items.get(i)?)))
        })
        .take(ITEMS_MAX)
}

/// The headlines read last, for the page in Settings: the same 20 the saver
/// takes turns with, however old, the newest first and undated ones after them.
#[must_use]
pub fn saver_recent_headlines(
    readings: &[SaverFeedReading],
    now_unix_ms: i64,
) -> Vec<SaverRecentHeadline> {
    let readings: Vec<&SaverFeedReading> = readings.iter().collect();
    let mut all: Vec<_> = in_turns(&readings)
        .map(|(r, item)| (r, item, item_age(item, now_unix_ms)))
        .collect();
    all.sort_by_key(|(_, _, age)| age.unwrap_or(i64::MAX));
    all.into_iter()
        .map(|(r, item, age)| {
            // Checked again: a shell's file could hold anything.
            let link = item.link.as_deref().and_then(item_link);
            let mut detail = r.source.clone();
            for part in [
                age.map(age_text),
                link.as_ref().map(|(_, host)| host.clone()),
            ]
            .into_iter()
            .flatten()
            {
                detail.push_str(" · ");
                detail.push_str(&part);
            }
            SaverRecentHeadline {
                text: item.title.clone(),
                detail,
                link: link.map(|(url, _)| url),
            }
        })
        .collect()
}

/// How long ago an item came out, ms; `None` when undated, or dated too far
/// ahead to be true.
fn item_age(item: &SaverFeedItem, now_unix_ms: i64) -> Option<i64> {
    let age = now_unix_ms.saturating_sub(item.at_unix_ms?);
    (age >= -AHEAD_MS).then_some(age.max(0))
}

fn age_text(age_ms: i64) -> String {
    if age_ms < 60_000 {
        "just now".to_owned()
    } else {
        ago(age_ms)
    }
}

/// "20 items, newest 2 h ago"; without the age when no item has a date.
#[must_use]
pub fn saver_feed_count(items: &[SaverFeedItem], now_unix_ms: i64) -> String {
    let count = match items.len() {
        1 => "1 item".to_owned(),
        n => format!("{n} items"),
    };
    match items.iter().filter_map(|i| item_age(i, now_unix_ms)).min() {
        Some(age) => format!("{count}, newest {}", age_text(age)),
        None => count,
    }
}

/// How long until a feed is read again, ms; `None` was never read.
#[must_use]
pub fn saver_feed_due_ms(read_at_unix_ms: Option<i64>, now_unix_ms: i64) -> i64 {
    due_ms(read_at_unix_ms, now_unix_ms)
}

/// The name for a feed's row and its headlines: its own, else its host.
#[must_use]
pub fn saver_feed_name(content: &SaverFeedContent, host: &str) -> String {
    if content.name.is_empty() {
        plain_text(host, NAME_MAX)
    } else {
        content.name.clone()
    }
}

/// What is wrong with a feed, in one short line for its row.
fn row_problem(problem: SaverFeedProblem) -> &'static str {
    use SaverFeedProblem as P;
    match problem {
        P::BadLink | P::Login => "Its link can’t be read",
        P::HttpOnly => "It only works over http",
        P::Unreachable => "Couldn’t reach it",
        P::TooLarge => "Too large (over 1 MB)",
        P::TextFormat => "Crema can’t read this feed’s text format",
        P::NotAFeed => "This isn’t an RSS, Atom or JSON feed",
    }
}

/// The line under a feed's name in Settings: "20 items, newest 2 h ago · read
/// 7:31", or "Couldn’t reach it · last read 7:31". `items` and `read_at` are
/// the last good read's, the time as the shell writes clock times.
#[must_use]
pub fn saver_feed_row(
    items: Option<&[SaverFeedItem]>,
    read_at: Option<&str>,
    problem: Option<SaverFeedProblem>,
    now_unix_ms: i64,
) -> String {
    match (problem, items, read_at) {
        (Some(p), _, Some(at)) => format!("{} · last read {at}", row_problem(p)),
        (Some(p), _, None) => row_problem(p).to_owned(),
        (None, Some(items), Some(at)) => {
            format!("{} · read {at}", saver_feed_count(items, now_unix_ms))
        }
        _ => "Not read yet".to_owned(),
    }
}

/// Why a link wasn't added, for the sheet. Never quotes the link.
#[must_use]
pub fn saver_feed_refusal(problem: SaverFeedProblem) -> &'static str {
    use SaverFeedProblem as P;
    match problem {
        P::BadLink => "That isn’t a web link.",
        P::Login => "Crema doesn’t read links with a user name or password in them.",
        P::HttpOnly => "This feed only works over http. Crema reads feeds over https only.",
        P::Unreachable => "Couldn’t reach it. Check the link and the connection.",
        P::TooLarge => "This feed is too large (over 1 MB).",
        P::TextFormat => "Crema can’t read this feed’s text format. It reads UTF-8 only.",
        P::NotAFeed => {
            "That page isn’t an RSS, Atom or JSON feed. Look for a “feed” or “RSS” link on the site."
        }
    }
}

// ── The shells' JSON bridges ─────────────────────────────────────────────

/// JSON bridge for [`saver_feed_link`]: the pasted text in, a `SaverFeedLink`
/// out.
///
/// # Errors
/// Invalid input JSON.
pub fn saver_feed_link_json(input_json: &str) -> Result<String, String> {
    bridge(input_json, |pasted: String| saver_feed_link(&pasted))
}

#[derive(Deserialize)]
struct ContentInput {
    reply: String,
    host: String,
}

/// JSON bridge for [`saver_feed`]: `{ reply, host }` in, a `SaverFeedContent`
/// out, named by its host when it gives no name.
///
/// # Errors
/// Invalid input JSON.
pub fn saver_feed_json(input_json: &str) -> Result<String, String> {
    bridge(input_json, |i: ContentInput| {
        let mut content = saver_feed(&i.reply);
        if content.problem.is_none() {
            content.name = saver_feed_name(&content, &i.host);
        }
        content
    })
}

/// JSON bridge for [`saver_wikipedia_url`]: the time in ms in, a URL out.
///
/// # Errors
/// Invalid input JSON.
pub fn saver_wikipedia_url_json(input_json: &str) -> Result<String, String> {
    bridge(input_json, saver_wikipedia_url)
}

/// JSON bridge for [`saver_wikipedia`]: the reply's text in, a
/// `SaverFeedContent` out.
///
/// # Errors
/// Invalid input JSON.
pub fn saver_wikipedia_json(input_json: &str) -> Result<String, String> {
    bridge(input_json, |reply: String| saver_wikipedia(&reply))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HeadlinesInput {
    readings: Vec<SaverFeedReading>,
    now_unix_ms: i64,
    rotation: u64,
    count: usize,
}

/// JSON bridge for [`saver_headlines`]:
/// `{ readings, nowUnixMs, rotation, count }` in, `SaverHeadline`s out.
///
/// # Errors
/// Invalid input JSON.
pub fn saver_headlines_json(input_json: &str) -> Result<String, String> {
    bridge(input_json, |i: HeadlinesInput| {
        saver_headlines(&i.readings, i.now_unix_ms, i.rotation, i.count)
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FeedDueInput {
    read_at_unix_ms: Option<i64>,
    now_unix_ms: i64,
}

/// JSON bridge for [`saver_feed_due_ms`]: `{ readAtUnixMs, nowUnixMs }` in,
/// milliseconds out.
///
/// # Errors
/// Invalid input JSON.
pub fn saver_feed_due_ms_json(input_json: &str) -> Result<String, String> {
    bridge(input_json, |i: FeedDueInput| {
        saver_feed_due_ms(i.read_at_unix_ms, i.now_unix_ms)
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RowInput {
    items: Option<Vec<SaverFeedItem>>,
    read_at: Option<String>,
    problem: Option<SaverFeedProblem>,
    now_unix_ms: i64,
}

/// JSON bridge for [`saver_feed_row`]: `{ items, readAt, problem, nowUnixMs }` in, the
/// line out.
///
/// # Errors
/// Invalid input JSON.
pub fn saver_feed_row_json(input_json: &str) -> Result<String, String> {
    bridge(input_json, |i: RowInput| {
        saver_feed_row(
            i.items.as_deref(),
            i.read_at.as_deref(),
            i.problem,
            i.now_unix_ms,
        )
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CountInput {
    items: Vec<SaverFeedItem>,
    now_unix_ms: i64,
}

/// JSON bridge for [`saver_feed_count`]: `{ items, nowUnixMs }` in, the text
/// out.
///
/// # Errors
/// Invalid input JSON.
pub fn saver_feed_count_json(input_json: &str) -> Result<String, String> {
    bridge(input_json, |i: CountInput| {
        saver_feed_count(&i.items, i.now_unix_ms)
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecentInput {
    readings: Vec<SaverFeedReading>,
    now_unix_ms: i64,
}

/// JSON bridge for [`saver_recent_headlines`]: `{ readings, nowUnixMs }` in,
/// `SaverRecentHeadline`s out.
///
/// # Errors
/// Invalid input JSON.
pub fn saver_recent_headlines_json(input_json: &str) -> Result<String, String> {
    bridge(input_json, |i: RecentInput| {
        saver_recent_headlines(&i.readings, i.now_unix_ms)
    })
}

/// JSON bridge for [`saver_feed_refusal`]: a `SaverFeedProblem` in, the line
/// out.
///
/// # Errors
/// Invalid input JSON.
pub fn saver_feed_refusal_json(input_json: &str) -> Result<String, String> {
    bridge(input_json, saver_feed_refusal)
}

#[cfg(test)]
mod tests;
