use serde::Deserialize;
use serde_json::Value;

// Reddit API listing wrapper

#[derive(Debug, Deserialize)]
pub struct Listing<T> {
    pub data: ListingData<T>,
}

#[derive(Debug, Deserialize)]
pub struct ListingData<T> {
    /// Cursor of the next page, `None` on the last one.
    pub after: Option<String>,
    pub children: Vec<Thing<T>>,
}

#[derive(Debug, Deserialize)]
pub struct Thing<T> {
    pub kind: String,
    pub data: T,
}

// Raw API response types

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct RawPost {
    pub id: String,
    pub title: String,
    pub author: String,
    pub subreddit: String,
    pub score: i64,
    pub upvote_ratio: f64,
    pub num_comments: i64,
    pub created_utc: f64,
    pub url: String,
    pub selftext: Option<String>,
    pub is_self: bool,
    pub permalink: String,
    pub link_flair_text: Option<String>,
}

impl Default for RawPost {
    fn default() -> Self {
        Self {
            id: String::new(),
            title: String::new(),
            author: String::new(),
            subreddit: String::new(),
            score: 0,
            upvote_ratio: 0.0,
            num_comments: 0,
            created_utc: 0.0,
            url: String::new(),
            selftext: None,
            is_self: false,
            permalink: String::new(),
            link_flair_text: None,
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct RawComment {
    pub id: Option<String>,
    pub author: Option<String>,
    pub body: Option<String>,
    pub score: Option<i64>,
    pub created_utc: Option<f64>,
    #[serde(default, deserialize_with = "deserialize_replies")]
    pub replies: Option<Listing<RawComment>>,
}

#[derive(Debug, Deserialize)]
pub struct RawUser {
    pub name: String,
    pub created_utc: f64,
    pub link_karma: i64,
    pub comment_karma: i64,
    #[serde(default)]
    pub is_gold: bool,
    #[serde(default)]
    pub is_mod: bool,
    #[serde(default)]
    pub verified: bool,
}

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct RawUserComment {
    pub id: String,
    pub author: Option<String>,
    pub body: String,
    pub score: i64,
    pub subreddit: String,
    pub created_utc: f64,
    pub link_title: String,
    pub permalink: Option<String>,
}

impl Default for RawUserComment {
    fn default() -> Self {
        Self {
            id: String::new(),
            author: None,
            body: String::new(),
            score: 0,
            subreddit: String::new(),
            created_utc: 0.0,
            link_title: String::new(),
            permalink: None,
        }
    }
}

// Formatted output types

#[derive(Debug)]
#[allow(dead_code)]
pub struct FormattedPost {
    pub id: String,
    pub title: String,
    pub author: String,
    pub subreddit: String,
    pub score: i64,
    pub upvote_ratio: f64,
    pub num_comments: i64,
    pub created_utc: f64,
    pub url: String,
    pub selftext: Option<String>,
    pub is_self: bool,
    pub permalink: String,
    pub flair: Option<String>,
}

#[derive(Debug)]
#[allow(dead_code)]
pub struct FormattedComment {
    pub id: String,
    pub author: String,
    pub body: String,
    pub score: i64,
    pub created_utc: f64,
    pub depth: u32,
    pub replies: Option<Vec<FormattedComment>>,
}

#[derive(Debug)]
#[allow(dead_code)]
pub struct FormattedUser {
    pub name: String,
    pub created_utc: f64,
    pub link_karma: i64,
    pub comment_karma: i64,
    pub is_gold: bool,
    pub is_mod: bool,
    pub verified: bool,
}

#[derive(Debug)]
#[allow(dead_code)]
pub struct UserComment {
    pub id: String,
    pub author: String,
    pub body: String,
    pub score: i64,
    pub subreddit: String,
    pub created_utc: f64,
    pub link_title: String,
    pub permalink: String,
}

/// One entry of the saved listing, which mixes posts and comments.
#[derive(Debug)]
pub enum SavedItem {
    Post(FormattedPost),
    Comment(UserComment),
}

impl SavedItem {
    /// `None` for an unknown kind or an unexpected shape, so that one odd item
    /// does not fail the whole page.
    pub fn from_thing(mut thing: Thing<Value>) -> Option<Self> {
        // `#[serde(default)]` covers missing keys but not nulls.
        if let Some(fields) = thing.data.as_object_mut() {
            fields.retain(|_, value| !value.is_null());
        }
        match thing.kind.as_str() {
            "t3" => serde_json::from_value::<RawPost>(thing.data)
                .ok()
                .map(|raw| Self::Post(raw.into())),
            "t1" => serde_json::from_value::<RawUserComment>(thing.data)
                .ok()
                .map(|raw| Self::Comment(raw.into())),
            _ => None,
        }
    }
}

// Conversions

impl From<RawPost> for FormattedPost {
    fn from(raw: RawPost) -> Self {
        Self {
            id: raw.id,
            title: raw.title,
            author: raw.author,
            subreddit: raw.subreddit,
            score: raw.score,
            upvote_ratio: raw.upvote_ratio,
            num_comments: raw.num_comments,
            created_utc: raw.created_utc,
            url: raw.url,
            selftext: raw.selftext.filter(|s| !s.is_empty()),
            is_self: raw.is_self,
            permalink: format!("https://reddit.com{}", raw.permalink),
            flair: raw.link_flair_text.filter(|s| !s.trim().is_empty()),
        }
    }
}

impl From<RawUser> for FormattedUser {
    fn from(raw: RawUser) -> Self {
        Self {
            name: raw.name,
            created_utc: raw.created_utc,
            link_karma: raw.link_karma,
            comment_karma: raw.comment_karma,
            is_gold: raw.is_gold,
            is_mod: raw.is_mod,
            verified: raw.verified,
        }
    }
}

impl From<RawUserComment> for UserComment {
    fn from(raw: RawUserComment) -> Self {
        Self {
            id: raw.id,
            author: raw.author.unwrap_or_default(),
            body: raw.body,
            score: raw.score,
            subreddit: raw.subreddit,
            created_utc: raw.created_utc,
            link_title: raw.link_title,
            permalink: format!("https://reddit.com{}", raw.permalink.unwrap_or_default()),
        }
    }
}

// Comment tree building

pub fn build_comment_tree(
    children: &[Thing<RawComment>],
    max_depth: u32,
    limit: u32,
) -> Vec<FormattedComment> {
    children
        .iter()
        .filter(|t| t.kind == "t1")
        .take(limit as usize)
        .filter_map(|t| format_comment(&t.data, 0, max_depth))
        .collect()
}

fn format_comment(raw: &RawComment, depth: u32, max_depth: u32) -> Option<FormattedComment> {
    let author = raw.author.as_ref()?;

    let mut comment = FormattedComment {
        id: raw.id.clone().unwrap_or_default(),
        author: author.clone(),
        body: raw.body.clone().unwrap_or_default(),
        score: raw.score.unwrap_or(0),
        created_utc: raw.created_utc.unwrap_or(0.0),
        depth,
        replies: None,
    };

    if depth < max_depth
        && let Some(ref replies_listing) = raw.replies
    {
        let replies: Vec<FormattedComment> = replies_listing
            .data
            .children
            .iter()
            .filter(|t| t.kind == "t1")
            .filter_map(|t| format_comment(&t.data, depth + 1, max_depth))
            .collect();
        if !replies.is_empty() {
            comment.replies = Some(replies);
        }
    }

    Some(comment)
}

// Custom deserializer for Reddit's replies field (either "" or a nested Listing)

fn deserialize_replies<'de, D>(deserializer: D) -> Result<Option<Listing<RawComment>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    if value.is_string() {
        Ok(None)
    } else if value.is_object() {
        serde_json::from_value(value)
            .map(Some)
            .map_err(serde::de::Error::custom)
    } else {
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post_from(json: &str) -> FormattedPost {
        let raw: RawPost = serde_json::from_str(json).unwrap();
        raw.into()
    }

    fn saved_from(json: &str) -> Option<SavedItem> {
        SavedItem::from_thing(serde_json::from_str(json).unwrap())
    }

    #[test]
    fn listing_cursor_is_read_when_string_null_or_missing() {
        let after = |json: &str| {
            serde_json::from_str::<Listing<Value>>(json)
                .unwrap()
                .data
                .after
        };
        assert_eq!(
            after(r#"{"data": {"children": [], "after": "t3_a"}}"#).as_deref(),
            Some("t3_a")
        );
        assert_eq!(after(r#"{"data": {"children": [], "after": null}}"#), None);
        assert_eq!(after(r#"{"data": {"children": []}}"#), None);
    }

    #[test]
    fn saved_item_follows_the_kind() {
        let post = r#"{"kind": "t3", "data": {"title": "t", "permalink": "/r/a/comments/1/t/"}}"#;
        let Some(SavedItem::Post(post)) = saved_from(post) else {
            panic!("expected a post");
        };
        assert_eq!(post.permalink, "https://reddit.com/r/a/comments/1/t/");

        let comment = r#"{"kind": "t1", "data": {"author": "bob", "link_title": "t",
            "permalink": "/r/a/comments/1/t/2/", "replies": ""}}"#;
        let Some(SavedItem::Comment(comment)) = saved_from(comment) else {
            panic!("expected a comment");
        };
        assert_eq!(comment.author, "bob");
        assert_eq!(comment.permalink, "https://reddit.com/r/a/comments/1/t/2/");
    }

    #[test]
    fn saved_item_tolerates_nulls_but_not_wrong_shapes() {
        let nulls = r#"{"kind": "t3", "data": {"title": null, "score": null, "author": "a"}}"#;
        assert!(matches!(saved_from(nulls), Some(SavedItem::Post(p)) if p.author == "a"));
        for odd in [
            r#"{"kind": "t5", "data": {}}"#,
            r#"{"kind": "t3", "data": {"score": "many"}}"#,
            r#"{"kind": "t1", "data": null}"#,
        ] {
            assert!(saved_from(odd).is_none(), "{odd}");
        }
    }

    #[test]
    fn null_author_does_not_break_user_comments() {
        let raw: RawUserComment =
            serde_json::from_str(r#"{"author": null, "permalink": null}"#).unwrap();
        assert_eq!(UserComment::from(raw).author, "");
    }

    #[test]
    fn flair_is_read_from_link_flair_text() {
        let post = post_from(r#"{"title": "t", "link_flair_text": "Meme"}"#);
        assert_eq!(post.flair.as_deref(), Some("Meme"));
    }

    #[test]
    fn missing_null_or_blank_flair_is_none() {
        assert_eq!(post_from(r#"{"title": "t"}"#).flair, None);
        assert_eq!(
            post_from(r#"{"title": "t", "link_flair_text": null}"#).flair,
            None
        );
        assert_eq!(
            post_from(r#"{"title": "t", "link_flair_text": "  "}"#).flair,
            None
        );
    }
}
