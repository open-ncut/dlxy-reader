use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub const DEFAULT_AUTHOR: &str = "匿名同学";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Post {
    pub id: String,
    pub author: String,
    pub title: Option<String>,
    pub content: String,
    pub tags: Vec<String>,
    pub images: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub comment_count: usize,
    pub comments: Vec<Comment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comment {
    pub id: String,
    pub post_id: String,
    pub author: String,
    pub content: String,
    pub created_at: DateTime<Utc>,
}

pub(crate) fn normalize_author(raw: Option<&str>) -> String {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_AUTHOR)
        .to_owned()
}

/// Trims leading and trailing whitespace in place without reallocating.
pub(crate) fn trim_in_place(s: &mut String) {
    s.truncate(s.trim_end().len());
    let leading = s.len() - s.trim_start().len();
    if leading > 0 {
        s.drain(..leading);
    }
}

#[cfg(test)]
mod tests {
    use super::trim_in_place;

    #[test]
    fn trim_in_place_handles_edges() {
        let mut s = "  hello world \n\t ".to_owned();
        trim_in_place(&mut s);
        assert_eq!(s, "hello world");

        let mut empty = "   \t\n  ".to_owned();
        trim_in_place(&mut empty);
        assert!(empty.is_empty());

        let mut clean = "中文内容".to_owned();
        trim_in_place(&mut clean);
        assert_eq!(clean, "中文内容");
    }
}
