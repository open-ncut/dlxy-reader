use std::collections::HashSet;
use std::num::NonZeroUsize;
use std::thread;
use std::time::Duration;

use aes::Aes128;
use anyhow::{Context, Result, bail};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use cbc::cipher::{BlockDecryptMut, KeyIvInit, block_padding::Pkcs7};
use chrono::{DateTime, Utc};
use reqwest::blocking::Client;
use reqwest::header::{CONTENT_TYPE, HeaderMap, HeaderValue};
use serde::de::{DeserializeOwned, Deserializer};
use serde::{Deserialize, Serialize};

use crate::model::{Comment, Post, normalize_author, trim_in_place};

const AES_KEY: &[u8; 16] = b"IVIVIV_LUYILAFEI";
const AES_IV: &[u8; 16] = b"XDXDXU_LUYILAFEI";

const HOME_FRESHKEY_URL: &str = "https://wm.dolacc.com/user/getHomeFreshkey";
const POSTLIST_URL: &str = "https://cdn5.dolacc.com/index.php/api/Postlist/index";
const POST_DETAIL_URL: &str = "https://cdn5.dolacc.com/index.php/api/wxPostv2/visitPostCdnpw";

type Aes128CbcDec = cbc::Decryptor<Aes128>;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
struct FreshKey(i64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(transparent)]
struct Cursor(i64);

impl Cursor {
    const INITIAL: Self = Self(-1);
}

#[derive(Debug, Clone)]
pub struct SyncConfig {
    pub school_id: u64,
    pub topic_id: u64,
    pub pages: NonZeroUsize,
    pub with_comments: bool,
    pub delay: Duration,
    pub timeout: Duration,
}

impl Default for SyncConfig {
    fn default() -> Self {
        Self {
            school_id: 12,
            topic_id: 0,
            pages: NonZeroUsize::MIN,
            with_comments: false,
            delay: Duration::from_millis(800),
            timeout: Duration::from_secs(15),
        }
    }
}

pub struct XiaoquanClient {
    client: Client,
    config: SyncConfig,
}

impl XiaoquanClient {
    /// Creates a new Xiaoquan HTTP client with the given sync configuration.
    ///
    /// # Errors
    /// Returns an error if the underlying HTTP client cannot be initialized.
    pub fn new(config: SyncConfig) -> Result<Self> {
        let mut headers = HeaderMap::new();
        headers.insert(
            CONTENT_TYPE,
            HeaderValue::from_static("application/json; charset=UTF-8"),
        );
        headers.insert("x-token", HeaderValue::from_static("x-token"));

        let client = Client::builder()
            .default_headers(headers)
            .timeout(config.timeout)
            .build()
            .context("failed to build HTTP client")?;

        Ok(Self { client, config })
    }

    fn sleep_polite(&self) {
        if !self.config.delay.is_zero() {
            thread::sleep(self.config.delay);
        }
    }

    fn get_api<T: DeserializeOwned, Q: Serialize + ?Sized>(
        &self,
        url: &str,
        endpoint: &str,
        query: &Q,
    ) -> Result<T> {
        let resp: ApiEnvelope<T> = self
            .client
            .get(url)
            .query(query)
            .send()
            .with_context(|| format!("request to {endpoint} failed"))?
            .error_for_status()
            .with_context(|| format!("{endpoint} returned non-2xx HTTP status"))?
            .json()
            .with_context(|| format!("failed to decode {endpoint} JSON"))?;

        resp.into_data(endpoint)
    }

    fn fetch_home_freshkey(&self) -> Result<FreshKey> {
        #[derive(Serialize)]
        struct Query {
            #[serde(rename = "toId")]
            topic_id: u64,
            #[serde(rename = "scId")]
            school_id: u64,
            #[serde(rename = "pageSize")]
            page_size: u8,
            lastindex: u8,
            keyword: &'static str,
        }

        let data: HomeFreshKeyData = self.get_api(
            HOME_FRESHKEY_URL,
            "getHomeFreshkey",
            &Query {
                topic_id: self.config.topic_id,
                school_id: self.config.school_id,
                page_size: 10,
                lastindex: 0,
                keyword: "",
            },
        )?;
        Ok(data.fresh_key)
    }

    fn fetch_timeline_page(&self, cursor: Cursor, fresh_key: FreshKey) -> Result<Vec<RawPost>> {
        #[derive(Serialize)]
        struct Query {
            #[serde(rename = "toId")]
            topic_id: u64,
            #[serde(rename = "scId")]
            school_id: u64,
            lastindex: Cursor,
            #[serde(rename = "freshKey")]
            fresh_key: FreshKey,
        }

        let endpoint = format!("Postlist/index (lastindex={})", cursor.0);
        let data: PostListData = self.get_api(
            POSTLIST_URL,
            &endpoint,
            &Query {
                topic_id: self.config.topic_id,
                school_id: self.config.school_id,
                lastindex: cursor,
                fresh_key,
            },
        )?;
        Ok(data.posts)
    }

    /// Fetches all flattened, time-sorted comments for a single post.
    ///
    /// # Errors
    /// Returns an error if the API request fails, returns a non-success status,
    /// or contains invalid comment timestamps.
    pub fn fetch_post_comments(&self, post_id: u64, fresh_key: i64) -> Result<Vec<Comment>> {
        self.fetch_post_comments_inner(post_id, FreshKey(fresh_key))
    }

    fn fetch_post_comments_inner(&self, post_id: u64, fresh_key: FreshKey) -> Result<Vec<Comment>> {
        #[derive(Serialize)]
        struct Query {
            #[serde(rename = "pId")]
            post_id: u64,
            nocache: u8,
            #[serde(rename = "orderType")]
            order_type: u8,
            freshkey: FreshKey,
        }

        let endpoint = format!("visitPostCdnpw (pId={post_id})");
        let data: PostDetailData = self.get_api(
            POST_DETAIL_URL,
            &endpoint,
            &Query {
                post_id,
                nocache: 0,
                order_type: 0,
                freshkey: fresh_key,
            },
        )?;

        let pid_str = post_id.to_string();
        let roots = data.post_dtl.comments.into_iter().chain(data.comments);
        collect_comments(roots, &pid_str)
    }
    /// Fetches timeline posts according to [`SyncConfig`], optionally including comments.
    ///
    /// # Errors
    /// Returns an error if any API request, JSON decoding, or AES decryption fails.
    pub fn fetch(&self) -> Result<Vec<Post>> {
        let fresh_key = self.fetch_home_freshkey()?;
        let mut cursor = Cursor::INITIAL;
        let mut seen_ids = HashSet::new();
        let mut posts = Vec::new();

        for page in 0..self.config.pages.get() {
            if page > 0 {
                self.sleep_polite();
            }

            let raw_posts = self.fetch_timeline_page(cursor, fresh_key)?;
            if raw_posts.is_empty() {
                break;
            }

            // Cursor advances using the last non-pinned post's id (pinned posts have old ids).
            let next_cursor = raw_posts
                .iter()
                .rev()
                .find(|p| !p.is_pinned)
                .or_else(|| raw_posts.last())
                .and_then(|p| i64::try_from(p.id).ok())
                .map(Cursor);

            for raw in raw_posts {
                let raw_id = raw.id;
                if !seen_ids.insert(raw_id) {
                    continue;
                }

                let commentsum = raw.commentsum;
                let post_freshkey = raw.freshkey;
                let mut post = Post::try_from(raw)?;
                if self.config.with_comments && commentsum > 0 {
                    self.sleep_polite();
                    let comments = self.fetch_post_comments_inner(raw_id, post_freshkey)?;
                    post.comment_count = comments.len();
                    post.comments = comments;
                }
                posts.push(post);
            }

            match next_cursor {
                Some(next) if next != cursor => cursor = next,
                _ => break,
            }
        }

        Ok(posts)
    }
}

/// Decrypts an AES-128-CBC PKCS7 Base64-encoded post body in place.
/// Fails fast on any invalid input.
fn decrypt_post_name(cipher_b64: &str) -> Result<String> {
    let trimmed = cipher_b64.trim();
    if trimmed.is_empty() {
        bail!("post ciphertext is empty");
    }

    let mut buf = BASE64
        .decode(trimmed)
        .context("failed to base64-decode post ciphertext")?;
    if buf.is_empty() || !buf.len().is_multiple_of(16) {
        bail!(
            "post ciphertext length {} is not a multiple of 16",
            buf.len()
        );
    }

    let plain_len = Aes128CbcDec::new(AES_KEY.into(), AES_IV.into())
        .decrypt_padded_mut::<Pkcs7>(&mut buf)
        .map_err(|_| anyhow::anyhow!("AES-128-CBC PKCS7 decryption/unpadding failed"))?
        .len();
    buf.truncate(plain_len);

    let mut text = String::from_utf8(buf).context("decrypted post body is not valid UTF-8")?;
    trim_in_place(&mut text);
    Ok(text)
}

#[derive(Debug, Deserialize)]
struct ApiEnvelope<T> {
    code: i64,
    #[serde(default)]
    msg: String,
    data: Option<T>,
}

impl<T> ApiEnvelope<T> {
    fn into_data(self, endpoint: &str) -> Result<T> {
        if self.code != 1 {
            bail!(
                "{endpoint} returned error code={} msg={}",
                self.code,
                self.msg
            );
        }
        self.data
            .with_context(|| format!("{endpoint} returned code=1 without data"))
    }
}

#[derive(Debug, Deserialize)]
struct HomeFreshKeyData {
    #[serde(rename = "freshKey")]
    fresh_key: FreshKey,
}

#[derive(Debug, Deserialize)]
struct PostListData {
    #[serde(default)]
    posts: Vec<RawPost>,
}

#[derive(Debug, Deserialize)]
struct PostDetailData {
    #[serde(rename = "postDtl")]
    post_dtl: RawPostDetail,
    #[serde(default)]
    comments: Vec<RawComment>,
}

#[derive(Debug, Deserialize)]
struct RawPostDetail {
    #[serde(default)]
    comments: Vec<RawComment>,
}

#[derive(Debug, Deserialize)]
struct RawPost {
    id: u64,
    name: String,
    #[serde(default, rename = "top", deserialize_with = "deserialize_top_flag")]
    is_pinned: bool,
    #[serde(default)]
    myimages: RawImages,
    #[serde(default)]
    createtime: i64,
    #[serde(default)]
    commentsum: u64,
    #[serde(default)]
    freshkey: FreshKey,
    #[serde(default)]
    user: Option<RawUser>,
    #[serde(default)]
    topic: Option<RawTopic>,
}

fn deserialize_top_flag<'de, D>(deserializer: D) -> std::result::Result<bool, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum TopValue {
        Str(String),
        Int(i64),
        Bool(bool),
    }

    Ok(match Option::<TopValue>::deserialize(deserializer)? {
        Some(TopValue::Str(s)) => s.trim() == "1",
        Some(TopValue::Int(n)) => n == 1,
        Some(TopValue::Bool(b)) => b,
        None => false,
    })
}

impl TryFrom<RawPost> for Post {
    type Error = anyhow::Error;

    fn try_from(raw: RawPost) -> Result<Self> {
        let content = decrypt_post_name(&raw.name)
            .with_context(|| format!("failed to decrypt post id={}", raw.id))?;
        if content.is_empty() {
            bail!("decrypted content is empty for post id={}", raw.id);
        }

        let author = normalize_author(raw.user.as_ref().and_then(|u| u.nickname.as_deref()));

        let (title, tags) = match raw
            .topic
            .as_ref()
            .and_then(|t| t.name.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(topic_name) => (Some(topic_name.to_owned()), vec![topic_name.to_owned()]),
            None => (None, Vec::new()),
        };

        let created_at = epoch_to_utc(raw.createtime).with_context(|| {
            format!(
                "invalid createtime {} for post id={}",
                raw.createtime, raw.id
            )
        })?;

        Ok(Self {
            id: raw.id.to_string(),
            author,
            title,
            content,
            tags,
            images: raw.myimages.into_vec(),
            created_at,
            comment_count: usize::try_from(raw.commentsum).unwrap_or(usize::MAX),
            comments: Vec::new(),
        })
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(untagged)]
enum RawImages {
    #[default]
    Empty,
    Csv(String),
    List(Vec<String>),
}

impl RawImages {
    fn into_vec(self) -> Vec<String> {
        match self {
            Self::Empty => Vec::new(),
            Self::Csv(s) => s
                .split(',')
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .map(ToOwned::to_owned)
                .collect(),
            Self::List(list) => list
                .into_iter()
                .filter_map(|mut s| {
                    trim_in_place(&mut s);
                    (!s.is_empty()).then_some(s)
                })
                .collect(),
        }
    }
}

#[derive(Debug, Deserialize)]
struct RawUser {
    nickname: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawTopic {
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawComment {
    id: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    username: Option<String>,
    #[serde(default)]
    user: Option<RawUser>,
    #[serde(default)]
    createtime: i64,
    #[serde(default)]
    comments: Vec<RawComment>,
}

fn collect_comments(
    roots: impl IntoIterator<Item = RawComment>,
    post_id: &str,
) -> Result<Vec<Comment>> {
    let mut stack: Vec<RawComment> = roots.into_iter().collect();
    stack.reverse();

    let mut seen = HashSet::new();
    let mut out = Vec::new();

    while let Some(mut raw) = stack.pop() {
        for child in raw.comments.into_iter().rev() {
            stack.push(child);
        }

        trim_in_place(&mut raw.name);
        if raw.name.is_empty() || !seen.insert(raw.id) {
            continue;
        }

        let author = normalize_author(
            raw.username
                .as_deref()
                .or_else(|| raw.user.as_ref().and_then(|u| u.nickname.as_deref())),
        );
        let created_at = epoch_to_utc(raw.createtime).with_context(|| {
            format!(
                "invalid createtime {} for comment id={} (post id={post_id})",
                raw.createtime, raw.id
            )
        })?;

        out.push(Comment {
            id: raw.id.to_string(),
            post_id: post_id.to_owned(),
            author,
            content: raw.name,
            created_at,
        });
    }

    out.sort_by_key(|c| c.created_at);
    Ok(out)
}

fn epoch_to_utc(ts: i64) -> Result<DateTime<Utc>> {
    DateTime::from_timestamp(ts, 0).with_context(|| format!("timestamp out of range: {ts}"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn decrypts_real_xiaoquan_ciphertext() {
        // Real captured ciphertext from Postlist/index (id=5840668)
        let plain = decrypt_post_name("VNmj2WWB2B3kDK/sFwBAAA==").unwrap();
        assert!(!plain.is_empty());
    }

    #[test]
    fn fails_fast_on_invalid_ciphertext() {
        assert!(decrypt_post_name("").is_err());
        assert!(decrypt_post_name("not-valid-base64!!!").is_err());
        assert!(decrypt_post_name("YWJj").is_err()); // 3 bytes, not block aligned
    }

    #[test]
    fn parses_raw_post_and_images_variants() {
        let json = r#"{
            "id": 5840668,
            "name": "VNmj2WWB2B3kDK/sFwBAAA==",
            "top": "1",
            "myimages": "https://a.example/1.jpg,https://a.example/2.jpg",
            "createtime": 1795795797,
            "commentsum": 2,
            "freshkey": 5,
            "user": {"nickname": "测试同学"},
            "topic": {"name": "投稿"}
        }"#;
        let raw: RawPost = serde_json::from_str(json).unwrap();
        assert!(raw.is_pinned);
        let post = Post::try_from(raw).unwrap();
        assert_eq!(post.id, "5840668");
        assert_eq!(post.author, "测试同学");
        assert_eq!(post.title.as_deref(), Some("投稿"));
        assert_eq!(post.tags, vec!["投稿"]);
        assert_eq!(post.images.len(), 2);
    }

    #[test]
    fn flattens_nested_comments_and_deduplicates() {
        let json = r#"{
            "id": 100,
            "name": "主评论",
            "username": "甲",
            "createtime": 1795795900,
            "comments": [
                {
                    "id": 101,
                    "name": "子回复",
                    "username": "乙",
                    "createtime": 1795795950,
                    "comments": []
                }
            ]
        }"#;
        let raw: RawComment = serde_json::from_str(json).unwrap();
        let out = collect_comments([raw], "5840665").unwrap();
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].id, "100");
        assert_eq!(out[1].id, "101");
        assert_eq!(out[1].author, "乙");
    }

    #[test]
    fn fails_fast_on_invalid_comment_timestamp() {
        let json = r#"{
            "id": 102,
            "name": "异常时间评论",
            "createtime": 999999999999999999
        }"#;
        let raw: RawComment = serde_json::from_str(json).unwrap();
        assert!(collect_comments([raw], "5840665").is_err());
    }
}
