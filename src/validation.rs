use std::sync::LazyLock;

use anyhow::{Result, bail};
use regex::Regex;

// The second form is a user profile (`u_` and the username), which Reddit also
// treats as a subreddit. It can be longer and can contain hyphens.
static SUBREDDIT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:[a-zA-Z0-9_]{1,21}|u_[a-zA-Z0-9_\-]{3,20})$").unwrap());

static USERNAME_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-zA-Z0-9_\-]{3,20}$").unwrap());

static POST_ID_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[a-z0-9]{1,10}$").unwrap());

static URL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)reddit\.com/r/([^/]+)/comments/([a-z0-9]+)").unwrap());

static SHORT_URL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)redd\.it/([a-z0-9]+)").unwrap());

pub fn validate_subreddit(name: &str) -> Result<String> {
    let cleaned = name.strip_prefix("r/").unwrap_or(name).trim();
    if cleaned.is_empty() || !SUBREDDIT_RE.is_match(cleaned) {
        bail!("Invalid subreddit name: {}", name);
    }
    Ok(cleaned.to_string())
}

pub fn validate_username(name: &str) -> Result<String> {
    let cleaned = name.strip_prefix("u/").unwrap_or(name).trim();
    if cleaned.is_empty() || !USERNAME_RE.is_match(cleaned) {
        bail!("Invalid username: {}", name);
    }
    Ok(cleaned.to_string())
}

pub fn validate_post_id(id: &str) -> Result<String> {
    let cleaned = id.trim();
    if cleaned.is_empty() || !POST_ID_RE.is_match(cleaned) {
        bail!("Invalid post ID: {}", id);
    }
    Ok(cleaned.to_string())
}

pub struct ExtractedPost {
    pub post_id: String,
    pub subreddit: Option<String>,
}

pub fn extract_post_id(input: &str) -> Result<ExtractedPost> {
    if let Some(caps) = URL_RE.captures(input) {
        let subreddit = validate_subreddit(&caps[1])?;
        let post_id = validate_post_id(&caps[2])?;
        return Ok(ExtractedPost {
            subreddit: Some(subreddit),
            post_id,
        });
    }

    if let Some(caps) = SHORT_URL_RE.captures(input) {
        let post_id = validate_post_id(&caps[1])?;
        return Ok(ExtractedPost {
            subreddit: None,
            post_id,
        });
    }

    let post_id = validate_post_id(input)?;
    Ok(ExtractedPost {
        subreddit: None,
        post_id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subreddits_and_profiles_are_valid() {
        let longest_profile = format!("u_{}", "a".repeat(20));
        for name in [
            "rust",
            "r/rust",
            "u_some-name",
            "r/u_some-name",
            &longest_profile,
        ] {
            assert!(validate_subreddit(name).is_ok(), "{name}");
        }
        for name in [
            "",
            "some-name",
            "a/b",
            "u_a/b",
            "u_../x",
            "a b",
            &"a".repeat(22),
        ] {
            assert!(validate_subreddit(name).is_err(), "{name}");
        }
    }
}
