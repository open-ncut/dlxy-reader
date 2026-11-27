# 库使用指南

用 `SyncConfig` 配参数，用 `XiaoquanClient` 发同步请求。

## 核心方法

| 方法 | 作用 |
| :--- | :--- |
| `fetch()` | 按配置拉时间线，返回 `Vec<Post>` |
| `fetch_timeline(cursor, since_id)` | 断点/增量拉取，返回 `TimelinePage` |
| `fetch_timeline_with_progress(cursor, since_id, cb)` | 同上，并在各阶段回调 `FetchProgress` |
| `fetch_post_detail(id, fresh_key)` | 拉单帖详情和评论（`None` 自动拿 key） |
| `fetch_post_comments(id, fresh_key)` | 只拉单帖全部评论（已按时间排序） |
| `fetch_post_freshkey(id)` | 查单帖刷新令牌、评论数与点赞数 |
| `fetch_topics()` / `fetch_top10()` | 拉话题分类 / 热门 Top 10 |

## 常用配置（`SyncConfig::default()`）

- `school_id: 12`（学校）、`topic_id: 0`（0 = 全部）、`pages: 1`（页数）
- `with_comments: false`（是否顺带拉评论）、`all_comment_pages: true`（自动翻完评论）
- `skip_invalid: false`（跳过坏数据并记入 `warnings`）
- `delay: 800ms`（请求间隔）、`max_retries: 2`（自动重试次数）、`token: None`（可选登录态）

## 增量拉取示例

```rust
let mut cfg = SyncConfig::default();
cfg.with_comments = true;
cfg.skip_invalid = true;

let client = XiaoquanClient::new(cfg)?;
let page = client.fetch_timeline(None, Some(last_seen_id))?;
```

超时、断连、429 和 5xx 会自动退避重试；业务侧可用 `err.is_retryable()` 判断。
