//! Hostile and odd replies. The plain cases are the shared vectors'.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use super::*;

fn rss(items: &str) -> String {
    format!("<rss><channel><title>N</title>{items}</channel></rss>")
}

fn titles(reply: &str) -> Vec<String> {
    let content = saver_feed(reply);
    assert_eq!(content.problem, None, "{reply:.80}");
    content.items.into_iter().map(|i| i.title).collect()
}

fn title(raw: &str) -> String {
    titles(&rss(&format!("<item><title>{raw}</title></item>"))).join("|")
}

fn problem(reply: &str) -> Option<SaverFeedProblem> {
    let content = saver_feed(reply);
    assert!(content.items.is_empty() && content.name.is_empty());
    content.problem
}

#[test]
fn an_entity_bomb_never_expands() {
    let mut dtd = String::from(r#"<!ENTITY lol "lol">"#);
    for i in 1..10 {
        let _ = write!(dtd, r#"<!ENTITY lol{i} "{}">"#, "&lol;".repeat(10));
    }
    let bomb = format!(
        r#"<?xml version="1.0"?><!DOCTYPE rss [{dtd}<!ENTITY file SYSTEM "file:///etc/hosts">]>{}"#,
        rss("<item><title>a&lol9;b&file;c</title></item>")
    );
    // As written, never expanded.
    assert_eq!(titles(&bomb), ["a&lol9;b&file;c"]);
}

#[test]
fn deep_nesting_is_refused() {
    let nested = |n: usize| rss(&format!("{}{}", "<a>".repeat(n), "</a>".repeat(n)));
    assert_eq!(
        problem(&nested(DEPTH_MAX - 1)),
        Some(SaverFeedProblem::NotAFeed)
    );
    assert!(titles(&nested(DEPTH_MAX - 2)).is_empty());
    // JSON has no such limit: a field that isn't read is skipped, not kept.
    let deep = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
    let json = |field: &str| {
        format!(r#"{{"version":"https://jsonfeed.org/version/1","items":[],"{field}":{deep}}}"#)
    };
    assert!(titles(&json("x")).is_empty());
    assert_eq!(problem(&json("title")), Some(SaverFeedProblem::NotAFeed));
}

#[test]
fn a_reply_over_the_limit_is_refused() {
    let feed = rss("<item><title>One</title></item>");
    let pad = |n: usize| format!("{feed}{}", " ".repeat(n - feed.len()));
    assert_eq!(titles(&pad(SAVER_FEED_REPLY_MAX)), ["One"]);
    assert_eq!(
        problem(&pad(SAVER_FEED_REPLY_MAX + 1)),
        Some(SaverFeedProblem::TooLarge)
    );
}

#[test]
fn it_stops_at_twenty_and_skips_repeats() {
    let items: String = (0..500)
        .map(|i| format!("<item><title>T{}</title></item>", i / 2))
        .collect();
    let read = titles(&rss(&items));
    assert_eq!(read.len(), ITEMS_MAX);
    assert_eq!(read[19], "T19");
}

#[test]
fn a_title_is_short_plain_text() {
    assert_eq!(title("Fish & chips"), "Fish & chips");
    assert_eq!(title("a &lt; b &amp;lt; c"), "a < b < c");
    assert_eq!(title("&lt;img src=x onerror=alert(1)&gt;Hi"), "Hi");
    assert_eq!(title("&lt;script&gt;bad()&lt;/script&gt;Hi"), "Hi");
    assert_eq!(title("Open &lt;a href="), "Open");
    assert_eq!(title("two\n\t  lines"), "two lines");
    assert_eq!(title("&#8217;&#x2019;&#0;&#xD800;&#99999999999;"), "’’");
    // A direction override can make a line read as something else.
    assert_eq!(title("safe&#x202E;gnp.exe\u{2066}x\u{7}"), "safegnp.exex");
    let long = title(&"ä".repeat(300));
    assert_eq!(long.chars().count(), TITLE_MAX);
    assert!(long.ends_with("ä…"));
    assert_eq!(title(&"b".repeat(TITLE_MAX)), "b".repeat(TITLE_MAX));
    let name = saver_feed(&format!(
        "<rss><channel><title>{}</title></channel></rss>",
        "n".repeat(99)
    ));
    assert_eq!(name.name.chars().count(), NAME_MAX);
}

/// Each is the full 1 MB of one shape that a careless scan reads in square time.
#[test]
fn a_hostile_reply_is_read_quickly() {
    let fill = |s: &str| s.repeat(SAVER_FEED_REPLY_MAX / s.len());
    let fit = |s: &str| {
        let room = SAVER_FEED_REPLY_MAX - 200;
        fill(s).chars().take(room).collect::<String>()
    };
    let started = Instant::now();
    for shape in [
        "<",
        "&",
        "&amp;",
        "&lt;",
        "&lt;!--",
        "&lt;style&gt;",
        "(",
        "a ",
    ] {
        let _ = saver_feed(&rss(&format!("<item><title>{}</title></item>", fit(shape))));
        let _ = saver_feed(&rss(&format!(
            "<item><title><![CDATA[{}]]></title></item>",
            fit(shape)
        )));
        let story = serde_json::to_string(&fit(shape)).unwrap();
        let _ = saver_wikipedia(&format!(r#"{{"news":[{{"story":{story}}}]}}"#));
    }
    for shape in [
        "<a>",
        "<a/>",
        "<!--",
        "<!DOCTYPE [",
        "<item><title>",
        "<x a='1' ",
    ] {
        let _ = saver_feed(&rss(&fit(shape)));
        let _ = saver_feed(&fit(shape));
    }
    // An unoptimised build; square time here is minutes.
    assert!(started.elapsed() < Duration::from_secs(20));
}

#[test]
fn no_message_can_carry_a_link() {
    let link = saver_feed_link("https://example.org/private?token=synthetic-secret");
    assert_eq!(link.host.as_deref(), Some("example.org"));
    assert!(
        saver_feed_link_json("\"https://e.org/synthetic-secret")
            .is_err_and(|e| !e.contains("secret"))
    );
    let refused = saver_feed_link("https://a:synthetic-secret@example.org/");
    assert_eq!((refused.url, refused.host), (None, None));
}

/// Feeds with random bytes changed, cut or repeated: any answer but a panic.
#[test]
fn a_damaged_reply_never_panics() {
    let seeds = [
        rss("<item><title>One &amp; &#233;&hellip; <![CDATA[<b>ä</b>]]></title></item>"),
        "<a:feed><a:title>é</a:title><a:entry><a:title type='html'>&lt;i&gt;x&lt;/i&gt;</a:title><a:link href='https://é.org/&amp;'/><a:updated>2026-12-22T09:00:00.12Z</a:updated></a:entry></a:feed>".into(),
        rss("<item><title>x</title><link>https://e.org/é</link><pubDate>Tue, 22 Dec 2026 10:00:00 +0100</pubDate></item>"),
        r#"{"version":"https://jsonfeed.org/version/1","title":"ä","items":[{"title":"<b>&eacute;</b>"}]}"#.into(),
        r#"{"news":[{"story":"<style>é</style>a (é pictured) &nbsp;"}]}"#.into(),
    ];
    let marks: Vec<char> = "<>&;#!-/()[]\"'\\{}é…a \u{202e}".chars().collect();
    let mut seed = 0x9e37_79b9_u32;
    let mut next = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as usize % below
    };
    for round in 0..20_000 {
        let mut text: Vec<char> = seeds[round % seeds.len()].chars().collect();
        for _ in 0..=next(6) {
            let at = next(text.len());
            match next(3) {
                0 => text[at] = marks[next(marks.len())],
                1 => text.insert(at, marks[next(marks.len())]),
                _ => text.truncate(at.max(1)),
            }
        }
        let text: String = text.into_iter().collect();
        let _ = saver_feed(&text);
        let _ = saver_wikipedia(&text);
        let _ = saver_feed_link(&text);
        assert!(plain_text(&text, TITLE_MAX).chars().count() <= TITLE_MAX);
    }
}

#[test]
fn dates_are_read_or_dropped() {
    // 2026-12-22T09:00:00Z
    const T: i64 = 1_797_930_000_000;
    for ok in [
        "Tue, 22 Dec 2026 09:00:00 GMT",
        "Tue, 22 Dec 2026 09:00:00",
        "22 December 2026 14:30 +0530",
        " 22 dec 26 01:00:00 PST ",
        "2026-12-22T09:00:00Z",
        "2026-12-22T09:00:00.5-00:00",
    ] {
        assert_eq!(feed_date(ok).map(|t| t - t % 1000), Some(T), "{ok}");
    }
    for bad in [
        "",
        "Tue",
        "22 Dec",
        "22 Foo 2026 09:00",
        "Tue, 22 Dec 2026 09:00:00 CET",
        "Tue, 22 Dec 2026 25:00:00 GMT",
        "99 Dec 2026 09:00 GMT",
        "22 Dec 9223372036854775807 09:00 GMT",
        "22 Dec 2026 9223372036854775807:00 GMT",
        "22 Dec 2026 09:00 +9",
        "2026-12-22T9223372036854775807:00Z",
        "2026-12-22T09:00:00.\u{e9}\u{e9}Z",
        "0001-01-01T00:00:00Z",
        "9999-12-31T00:00:00Z",
    ] {
        assert_eq!(feed_date(bad), None, "{bad}");
    }
}

/// The date parser a backup's rows use too: hostile text is no date, not a panic.
#[test]
fn an_iso_date_never_panics() {
    for bad in [
        "2026-12-22T09:00:00.\u{e9}\u{e9}Z",
        "2026-12-22T9223372036854775807:00:00Z",
        "2026-12-22T09:00:9223372036854775807Z",
        "2026-12-22T-9:00:00Z",
    ] {
        assert_eq!(parse_iso_datetime_ms(bad), None, "{bad}");
    }
}

/// What a tap can open: a whole https address with no login, or nothing.
#[test]
fn an_items_link_is_https_or_nothing() {
    let link = |raw: &str| item_link(raw).map(|(url, _)| url);
    assert_eq!(
        link(" https://e.org/a#b ").as_deref(),
        Some("https://e.org/a")
    );
    assert_eq!(link("HTTP://E.org/a").as_deref(), Some("https://e.org/a"));
    for bad in [
        "",
        "/a",
        "//e.org/a",
        "e.org/a",
        "feed://e.org/a",
        "javascript://e.org/%0aalert(1)",
        "intent://e.org/#Intent;scheme=https;end",
        "file:///sdcard/a",
        "content://e/a",
        "https://user:pw@e.org/",
        "https://e.org\\@x.org/",
        "https://e.org/a b",
        "https:///a",
    ] {
        assert_eq!(link(bad), None, "{bad}");
    }
    assert_eq!(
        link(&format!("https://e.org/{}", "a".repeat(LINK_MAX))),
        None
    );
}
