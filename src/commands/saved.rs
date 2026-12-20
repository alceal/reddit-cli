use std::str::FromStr;

use anyhow::{Context, Result, bail};
use serde_json::Value;

use crate::client::RedditClient;
use crate::format::print_saved;
use crate::models::{Listing, SavedItem};
use crate::output::errln;
use crate::validation::validate_username;

/// The most Reddit returns per request.
const PAGE_SIZE: u32 = 100;
/// Three times what Reddit's cap of about 1000 items needs. Only a listing that
/// never ends gets this far.
const MAX_PAGES: usize = 30;

/// Text as it is compared, applied to the query and to the searched text alike.
/// Lowercased, without double quotes, and without the backslashes Reddit's
/// editor puts before markdown characters (`serde\_json`).
fn fold(text: &str) -> String {
    text.to_lowercase()
        // `İ` lowercases to `i` plus U+0307, a combining dot.
        .replace(['\\', '"', '\u{307}'], "")
        // `Σ` lowercases to `ς` at the end of a word and to `σ` elsewhere.
        .replace('ς', "σ")
}

/// Search words. An item matches when it contains all of them.
#[derive(Debug, Clone)]
pub struct Query(Vec<String>);

impl FromStr for Query {
    type Err = anyhow::Error;

    fn from_str(input: &str) -> Result<Self> {
        let words: Vec<String> = fold(input).split_whitespace().map(str::to_string).collect();
        if words.is_empty() {
            bail!("the query is blank, leave it out to list your most recent saved items");
        }
        Ok(Self(words))
    }
}

struct Filter {
    query: Option<Query>,
    subreddit: Option<String>,
}

impl Filter {
    fn is_empty(&self) -> bool {
        self.query.is_none() && self.subreddit.is_none()
    }

    fn matches(&self, item: &SavedItem) -> bool {
        let (title, body, subreddit, author) = match item {
            SavedItem::Post(p) => (
                &p.title,
                p.selftext.as_deref().unwrap_or_default(),
                &p.subreddit,
                &p.author,
            ),
            SavedItem::Comment(c) => (&c.link_title, c.body.as_str(), &c.subreddit, &c.author),
        };
        if let Some(wanted) = &self.subreddit
            && !wanted.eq_ignore_ascii_case(subreddit)
        {
            return false;
        }
        // Words contain no whitespace, so none can match across two fields.
        self.query.as_ref().is_none_or(|Query(words)| {
            let text = fold(&format!("{title}\n{body}\nr/{subreddit}\nu/{author}"));
            words.iter().all(|word| text.contains(word))
        })
    }
}

#[derive(Debug, Clone, Copy)]
enum Kind {
    Any,
    Posts,
    Comments,
}

impl Kind {
    fn noun(self) -> &'static str {
        match self {
            Self::Any => "items",
            Self::Posts => "posts",
            Self::Comments => "comments",
        }
    }

    /// How many items a list must have had for its end to be reported as
    /// possibly Reddit's cap. Below 1000 because Reddit can leave out removed
    /// items. For a single kind any list longer than one page counts, because
    /// the cap may apply before Reddit filters by kind.
    fn cap_note_from(self) -> usize {
        match self {
            Self::Any => 800,
            Self::Posts | Self::Comments => PAGE_SIZE as usize + 1,
        }
    }
}

fn page_params<'a>(
    page_size: &'a str,
    kind: Kind,
    after: Option<&'a str>,
) -> Vec<(&'static str, &'a str)> {
    let mut params = vec![("limit", page_size)];
    match kind {
        Kind::Any => {}
        Kind::Posts => params.push(("type", "links")),
        Kind::Comments => params.push(("type", "comments")),
    }
    if let Some(after) = after {
        params.push(("after", after));
    }
    params
}

#[derive(Debug, PartialEq)]
enum End {
    LimitReached,
    ListEnded,
}

#[derive(Default)]
struct Scan {
    items: Vec<SavedItem>,
    /// Items that were read and compared with the filter.
    searched: usize,
    /// Items of an unknown kind or shape.
    skipped: usize,
}

impl Scan {
    /// Pages through the listing until `limit` items match or the list ends.
    /// After an error, `self` still holds what was found before it.
    async fn run(
        &mut self,
        filter: &Filter,
        limit: usize,
        mut fetch: impl AsyncFnMut(Option<&str>) -> Result<Listing<Value>>,
    ) -> Result<End> {
        let mut cursor: Option<String> = None;
        for _ in 0..MAX_PAGES {
            let page = fetch(cursor.as_deref()).await?.data;
            // Sending a blank cursor back would start again from the first page.
            let next = page.after.filter(|after| !after.is_empty());
            if next.is_some() && next == cursor {
                bail!("Reddit sent the same page of saved items twice");
            }
            for thing in page.children {
                let Some(item) = SavedItem::from_thing(thing) else {
                    self.skipped += 1;
                    continue;
                };
                self.searched += 1;
                if filter.matches(&item) {
                    self.items.push(item);
                    if self.items.len() == limit {
                        return Ok(End::LimitReached);
                    }
                }
            }
            if next.is_none() {
                if self.searched == 0 && self.skipped > 0 {
                    bail!("None of the saved items Reddit returned could be read");
                }
                return Ok(End::ListEnded);
            }
            cursor = next;
        }
        bail!("Reddit kept sending pages without ending the list of saved items");
    }

    fn empty_message(&self, filter: &Filter, kind: Kind) -> String {
        let noun = kind.noun();
        if filter.is_empty() || self.searched == 0 {
            format!("No saved {noun} found.")
        } else {
            let searched = self.searched;
            format!("No matching saved {noun} found ({searched} searched).")
        }
    }

    /// What the user should know about the results, for stderr.
    fn notes(&self, kind: Kind, outcome: &Result<End>) -> Vec<String> {
        let Self {
            searched, skipped, ..
        } = self;
        let (noun, seen) = (kind.noun(), searched + skipped);
        let mut notes = Vec::new();
        if *skipped > 0 {
            notes.push(format!(
                "Note: skipped {skipped} of {seen} saved {noun} that could not be read."
            ));
        }
        match outcome {
            Err(_) if *searched > 0 => notes.push(format!(
                "Note: stopped after {searched} saved {noun}, so the results are incomplete."
            )),
            Ok(End::ListEnded) if seen >= kind.cap_note_from() => notes.push(format!(
                "Note: searched all {searched} saved {noun} Reddit returned. Reddit lists only \
                 about the 1000 most recent saves, so older ones may be missing."
            )),
            _ => {}
        }
        notes
    }
}

pub async fn execute(
    client: &RedditClient,
    query: Option<Query>,
    subreddit: Option<String>,
    posts: bool,
    comments: bool,
    limit: u32,
) -> Result<()> {
    let username = validate_username(client.username()).with_context(|| {
        format!(
            "REDDIT_USERNAME is not a valid Reddit username: {}",
            client.username()
        )
    })?;
    let endpoint = format!("/user/{}/saved", username);
    let kind = match (posts, comments) {
        (true, _) => Kind::Posts,
        (_, true) => Kind::Comments,
        _ => Kind::Any,
    };
    let filter = Filter { query, subreddit };
    // Without a filter the first page is normally the whole answer.
    let page_size = if filter.is_empty() { limit } else { PAGE_SIZE }.to_string();

    let mut scan = Scan::default();
    let outcome = scan
        .run(&filter, limit as usize, async |after: Option<&str>| {
            client
                .get(&endpoint, &page_params(&page_size, kind, after))
                .await
        })
        .await;

    // A search that failed must not claim that nothing was found.
    if outcome.is_ok() || !scan.items.is_empty() {
        print_saved(&scan.items, &scan.empty_message(&filter, kind));
    }
    for note in scan.notes(kind, &outcome) {
        errln!("{note}");
    }
    outcome.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn post(title: &str) -> Value {
        json!({"kind": "t3", "data": {
            "title": title, "selftext": "Body text", "subreddit": "rust", "author": "alice",
        }})
    }

    fn comment(body: &str) -> Value {
        json!({"kind": "t1", "data": {
            "link_title": "Thread title", "body": body, "subreddit": "Python", "author": "bob",
        }})
    }

    fn item(thing: Value) -> SavedItem {
        SavedItem::from_thing(serde_json::from_value(thing).unwrap()).unwrap()
    }

    fn filter(query: &str, subreddit: &str) -> Filter {
        Filter {
            query: (!query.is_empty()).then(|| query.parse().unwrap()),
            subreddit: (!subreddit.is_empty()).then(|| subreddit.to_string()),
        }
    }

    fn page(children: Vec<Value>, after: Option<&str>) -> Result<Listing<Value>> {
        Ok(serde_json::from_value(
            json!({"data": {"children": children, "after": after}}),
        )?)
    }

    /// Runs a scan over canned pages. Also returns the cursors it asked for.
    async fn run(
        pages: Vec<Result<Listing<Value>>>,
        filter: &Filter,
        limit: usize,
    ) -> (Scan, Result<End>, Vec<Option<String>>) {
        let mut pages = pages.into_iter();
        let mut cursors = Vec::new();
        let mut scan = Scan::default();
        let outcome = scan
            .run(filter, limit, async |after: Option<&str>| {
                cursors.push(after.map(str::to_string));
                pages.next().expect("asked for a page past the end")
            })
            .await;
        (scan, outcome, cursors)
    }

    fn counted(searched: usize, skipped: usize) -> Scan {
        Scan {
            searched,
            skipped,
            ..Scan::default()
        }
    }

    #[test]
    fn query_matches_every_field_ignoring_case() {
        let (post, comment) = (item(post("Async Runtimes")), item(comment("Use Tokio")));
        for query in ["ASYNC", "body", "Rust", "r/rust", "Alice", "u/alice"] {
            assert!(filter(query, "").matches(&post), "{query}");
        }
        for query in ["thread", "tokio", "python", "BOB"] {
            assert!(filter(query, "").matches(&comment), "{query}");
        }
        assert!(!filter("tokio", "").matches(&post));
    }

    #[test]
    fn every_word_must_match_in_any_field_and_order() {
        let post = item(post("Async Runtimes"));
        assert!(filter("alice  run async", "").matches(&post));
        assert!(!filter("async tokio", "").matches(&post));
        // "Runtimes" and "Body" are the end of one field and the start of the next.
        assert!(!filter("runtimesbody", "").matches(&post));
    }

    #[test]
    fn query_ignores_case_beyond_ascii_and_markdown_escapes() {
        assert!(filter("canción", "").matches(&item(post("CANCIÓN"))));
        assert!(filter("istanbul", "").matches(&item(post("İstanbul"))));
        assert!(filter("ΦΙΛΟΣ", "").matches(&item(post("ΦΙΛΟΣΟΦΙΑ"))));
        assert!(filter("serde_json", "").matches(&item(comment(r"try serde\_json"))));
        assert!(filter(r"c:\users", "").matches(&item(comment(r"in C:\Users"))));
    }

    #[test]
    fn double_quotes_are_ignored() {
        let (plain, quoted) = (
            item(post("Async Runtimes")),
            item(post(r#"The "async" way"#)),
        );
        assert!(filter(r#""async runtimes""#, "").matches(&plain));
        assert!(filter("the async way", "").matches(&quoted));
    }

    #[test]
    fn blank_query_is_an_error() {
        for query in ["", "  ", "\u{a0}", "\\", "\"\""] {
            assert!(query.parse::<Query>().is_err(), "{query:?}");
        }
    }

    #[test]
    fn subreddit_filter_is_exact_and_ignores_case() {
        let post = item(post("Async"));
        assert!(filter("", "RUST").matches(&post));
        assert!(!filter("", "rus").matches(&post));
        assert!(filter("async", "rust").matches(&post));
        assert!(!filter("tokio", "rust").matches(&post));
    }

    #[test]
    fn params_carry_page_size_type_and_cursor() {
        assert_eq!(page_params("25", Kind::Any, None), [("limit", "25")]);
        assert_eq!(
            page_params("100", Kind::Posts, Some("t3_a")),
            [("limit", "100"), ("type", "links"), ("after", "t3_a")]
        );
        assert_eq!(
            page_params("100", Kind::Comments, None),
            [("limit", "100"), ("type", "comments")]
        );
    }

    #[tokio::test]
    async fn follows_the_cursor_until_the_list_ends() {
        for last in [None, Some("")] {
            let pages = vec![
                page(vec![post("hit 1"), post("other")], Some("a")),
                page(vec![], Some("b")),
                page(vec![comment("hit 2")], last),
            ];
            let (scan, outcome, cursors) = run(pages, &filter("hit", ""), 25).await;
            assert_eq!(outcome.unwrap(), End::ListEnded);
            assert_eq!(cursors, [None, Some("a".into()), Some("b".into())]);
            assert_eq!((scan.items.len(), scan.searched), (2, 3));
            assert!(matches!(scan.items[0], SavedItem::Post(_)));
            assert!(matches!(scan.items[1], SavedItem::Comment(_)));
        }
    }

    #[tokio::test]
    async fn stops_at_the_limit_without_another_request() {
        let children = vec![post("other"), post("hit 1"), post("hit 2"), post("hit 3")];
        let pages = vec![page(children, Some("a"))];
        let (scan, outcome, cursors) = run(pages, &filter("hit", ""), 2).await;
        assert_eq!(outcome.unwrap(), End::LimitReached);
        assert_eq!((scan.items.len(), scan.searched, cursors.len()), (2, 3, 1));
    }

    #[tokio::test]
    async fn a_failed_page_keeps_earlier_matches() {
        let pages = vec![
            page(vec![post("hit"), post("other")], Some("a")),
            Err(anyhow::anyhow!("Rate limited")),
        ];
        let (scan, outcome, _) = run(pages, &filter("hit", ""), 25).await;
        assert_eq!(scan.items.len(), 1);
        assert_eq!(
            scan.notes(Kind::Any, &outcome),
            ["Note: stopped after 2 saved items, so the results are incomplete."]
        );
        assert_eq!(outcome.unwrap_err().to_string(), "Rate limited");
    }

    #[tokio::test]
    async fn a_repeated_page_is_an_error_without_duplicates() {
        let pages = vec![
            page(vec![post("hit")], Some("a")),
            page(vec![post("hit")], Some("a")),
        ];
        let (scan, outcome, _) = run(pages, &filter("hit", ""), 25).await;
        assert!(outcome.is_err());
        assert_eq!(scan.items.len(), 1);
    }

    #[tokio::test]
    async fn a_list_that_never_ends_is_an_error() {
        let pages = (0..=MAX_PAGES)
            .map(|n| page(vec![post("other")], Some(&n.to_string())))
            .collect();
        let (_, outcome, cursors) = run(pages, &filter("hit", ""), 25).await;
        assert!(outcome.is_err());
        assert_eq!(cursors.len(), MAX_PAGES);
    }

    #[tokio::test]
    async fn unreadable_items_are_skipped_unless_all_are() {
        let odd = || json!({"kind": "t5", "data": {}});
        let (scan, outcome, _) = run(
            vec![page(vec![odd(), post("1")], None)],
            &filter("", ""),
            25,
        )
        .await;
        assert_eq!(
            scan.notes(Kind::Any, &outcome),
            ["Note: skipped 1 of 2 saved items that could not be read."]
        );
        assert_eq!((outcome.unwrap(), scan.items.len()), (End::ListEnded, 1));

        let (_, outcome, _) = run(vec![page(vec![odd()], None)], &filter("", ""), 25).await;
        assert!(outcome.is_err());
    }

    #[test]
    fn cap_note_appears_only_when_a_long_list_ended() {
        let noted = |scan: Scan, kind, end| !scan.notes(kind, &Ok(end)).is_empty();
        assert!(noted(counted(850, 0), Kind::Any, End::ListEnded));
        assert!(!noted(counted(799, 0), Kind::Any, End::ListEnded));
        assert!(!noted(counted(1000, 0), Kind::Any, End::LimitReached));
        assert!(noted(counted(400, 0), Kind::Posts, End::ListEnded));
        assert!(!noted(counted(100, 0), Kind::Comments, End::ListEnded));
        assert_eq!(
            counted(990, 0).notes(Kind::Any, &Ok(End::ListEnded)),
            [
                "Note: searched all 990 saved items Reddit returned. Reddit lists only about \
              the 1000 most recent saves, so older ones may be missing."
            ]
        );
    }

    #[test]
    fn empty_message_says_how_much_was_searched() {
        let (none, some) = (filter("", ""), filter("tokio", ""));
        assert_eq!(
            counted(0, 0).empty_message(&none, Kind::Any),
            "No saved items found."
        );
        assert_eq!(
            counted(0, 0).empty_message(&some, Kind::Posts),
            "No saved posts found."
        );
        assert_eq!(
            counted(312, 0).empty_message(&some, Kind::Comments),
            "No matching saved comments found (312 searched)."
        );
        assert_eq!(
            counted(40, 0).empty_message(&filter("", "golang"), Kind::Any),
            "No matching saved items found (40 searched)."
        );
    }
}
