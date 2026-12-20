mod client;
mod commands;
mod format;
mod models;
mod output;
mod validation;

use clap::{Parser, Subcommand};
use std::path::PathBuf;

use commands::saved::Query;
use format::sanitize;
use output::errln;
use validation::validate_subreddit;

fn load_env() {
    // CWD .env first (preserves dev workflow), then ~/.config/reddit-cli/.env
    // as a fallback for globally-installed users. dotenvy does not override
    // already-set vars, so CWD wins when both files define the same key.
    dotenvy::dotenv().ok();
    if let Some(path) = xdg_env_path() {
        dotenvy::from_path(&path).ok();
    }
}

fn xdg_env_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("reddit-cli").join(".env"))
}

#[derive(Parser)]
#[command(name = "reddit-cli", version, about = "A CLI for browsing Reddit")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Browse posts from a subreddit
    Browse {
        /// Subreddit name (without r/ prefix)
        subreddit: String,
        /// Sort order: hot, new, top, rising, controversial
        #[arg(short, long, default_value = "hot", value_parser = clap::builder::PossibleValuesParser::new(["hot", "new", "top", "rising", "controversial"]))]
        sort: String,
        /// Number of posts to fetch (1-100)
        #[arg(short, long, default_value_t = 25, value_parser = clap::value_parser!(u32).range(1..=100))]
        limit: u32,
        /// Time filter for top/controversial: hour, day, week, month, year, all
        #[arg(short, long, default_value = "day", value_parser = clap::builder::PossibleValuesParser::new(["hour", "day", "week", "month", "year", "all"]))]
        time: String,
    },
    /// Search Reddit
    Search {
        /// Search query
        query: String,
        /// Subreddit to search within
        #[arg(short = 'r', long)]
        subreddit: Option<String>,
        /// Sort order: relevance, hot, top, new, comments
        #[arg(short, long, default_value = "relevance", value_parser = clap::builder::PossibleValuesParser::new(["relevance", "hot", "top", "new", "comments"]))]
        sort: String,
        /// Number of results (1-100)
        #[arg(short, long, default_value_t = 25, value_parser = clap::value_parser!(u32).range(1..=100))]
        limit: u32,
        /// Time filter: hour, day, week, month, year, all
        #[arg(short, long, default_value = "all", value_parser = clap::builder::PossibleValuesParser::new(["hour", "day", "week", "month", "year", "all"]))]
        time: String,
    },
    /// List or search your saved posts and comments
    ///
    /// Without a query, lists the items you saved most recently. With one, lists
    /// those that contain every word of it, in any order, in their title, body,
    /// subreddit or author. Case is ignored and parts of words match too.
    Saved {
        /// Words to look for, leave out to list your most recent saved items
        query: Option<Query>,
        /// Only items saved from this subreddit
        #[arg(short = 'r', long, value_parser = validate_subreddit)]
        subreddit: Option<String>,
        /// Only saved posts
        #[arg(long, conflicts_with = "comments")]
        posts: bool,
        /// Only saved comments
        #[arg(long)]
        comments: bool,
        /// Number of results (1-100)
        #[arg(short, long, default_value_t = 25, value_parser = clap::value_parser!(u32).range(1..=100))]
        limit: u32,
    },
    /// Get post details with comments
    Post {
        /// Post ID or full Reddit URL
        post_id: String,
        /// Maximum depth of comment replies (0-10)
        #[arg(short, long, default_value_t = 3, value_parser = clap::value_parser!(u32).range(0..=10))]
        depth: u32,
        /// Maximum number of top-level comments (1-200)
        #[arg(short, long, default_value_t = 50, value_parser = clap::value_parser!(u32).range(1..=200))]
        limit: u32,
    },
    /// Get user profile and activity
    User {
        /// Reddit username (without u/ prefix)
        username: String,
        /// Include recent posts
        #[arg(short, long)]
        posts: bool,
        /// Include recent comments
        #[arg(short, long)]
        comments: bool,
    },
    /// Get comments from a post
    Comments {
        /// Post ID or full Reddit URL
        post_id: String,
        /// Sort order: best, top, new, controversial, old, qa
        #[arg(short, long, default_value = "best", value_parser = clap::builder::PossibleValuesParser::new(["best", "top", "new", "controversial", "old", "qa"]))]
        sort: String,
        /// Maximum number of comments (1-200)
        #[arg(short, long, default_value_t = 50, value_parser = clap::value_parser!(u32).range(1..=200))]
        limit: u32,
    },
}

#[tokio::main]
async fn main() {
    load_env();
    let cli = Cli::parse();

    let client = match client::RedditClient::new() {
        Ok(c) => c,
        Err(e) => {
            errln!("Error: {}", sanitize(&e.to_string()));
            std::process::exit(1);
        }
    };

    let result = match cli.command {
        Commands::Browse {
            subreddit,
            sort,
            limit,
            time,
        } => commands::browse::execute(&client, &subreddit, &sort, limit, &time).await,
        Commands::Search {
            query,
            subreddit,
            sort,
            limit,
            time,
        } => {
            commands::search::execute(&client, &query, subreddit.as_deref(), &sort, limit, &time)
                .await
        }
        Commands::Saved {
            query,
            subreddit,
            posts,
            comments,
            limit,
        } => commands::saved::execute(&client, query, subreddit, posts, comments, limit).await,
        Commands::Post {
            post_id,
            depth,
            limit,
        } => commands::post::execute(&client, &post_id, depth, limit).await,
        Commands::User {
            username,
            posts,
            comments,
        } => commands::user::execute(&client, &username, posts, comments).await,
        Commands::Comments {
            post_id,
            sort,
            limit,
        } => commands::comments::execute(&client, &post_id, &sort, limit).await,
    };

    if let Err(e) = result {
        errln!("Error: {}", sanitize(&e.to_string()));
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(["reddit-cli", "saved"].iter().chain(args))
    }

    #[test]
    fn saved_lists_the_25_most_recent_items_by_default() {
        assert!(matches!(
            parse(&[]).unwrap().command,
            Commands::Saved {
                query: None,
                subreddit: None,
                posts: false,
                comments: false,
                limit: 25,
            }
        ));
    }

    #[test]
    fn saved_accepts_a_query_with_filters() {
        let cli = parse(&["tokio", "-r", "r/rust", "--comments", "-l", "100"]).unwrap();
        let Commands::Saved {
            query,
            subreddit,
            comments,
            limit,
            ..
        } = cli.command
        else {
            panic!("expected saved");
        };
        assert!(query.is_some() && comments);
        assert_eq!((subreddit.as_deref(), limit), (Some("rust"), 100));
        assert!(matches!(
            parse(&["--posts"]).unwrap().command,
            Commands::Saved {
                posts: true,
                comments: false,
                ..
            }
        ));
    }

    #[test]
    fn saved_rejects_bad_arguments() {
        let bad: [&[&str]; 8] = [
            &["--posts", "--comments"],
            &["--comments", "--posts"],
            &["--limit", "0"],
            &["--limit", "101"],
            &["-r", "no such sub"],
            &[" "],
            &["--sort", "new"],
            &["two", "words"],
        ];
        for args in bad {
            assert!(parse(args).is_err(), "{args:?}");
        }
    }
}
