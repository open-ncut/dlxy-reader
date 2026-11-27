# 工作原理与边界

## 请求链路

客户端只调用三个只读域名（可通过 `SyncConfig.endpoints` 替换）：

1. `wm.dolacc.com`：拿刷新令牌 `freshKey`
2. `cdn5.dolacc.com`：拉时间线、帖子详情、话题和热榜
3. `alipro.dolacc.cn`：评论超过一页时继续翻页

## 解密、翻页与限速

- **自动解密**：列表和详情的帖子正文是 AES-128-CBC 密文，库内自动解密；评论、话题、热榜本身是明文。
- **游标翻页**：取本页最后一条**非置顶帖** ID 当下一页游标，避免被老置顶帖卡住。
- **礼貌限速**：分页与拉评论间隔默认 `800ms`，临时网络错误自动重试。

## 辅助脚本与边界

`scripts/` 下有调研用脚本：`wxapkg.py`（解小程序包）、`inspect_traffic.py`（抓包）、`decode_capture.py`（解密导出 JSONL）。

注意：
- 只做只读拉取，不含发帖、点赞等写操作。
- `token` 和 `capture_logs/` 含个人账号信息，勿提交或外传。
- 小程序升级后接口可能变动，排查见 [小程序逆向](reverse-engineering.md)。
