# 校圈小程序抓包实验记录

> 记录日期：2026-11-28  
> 目的：验证 Linux 桌面 + Flatpak 微信环境下对「校圈」小程序时间线进行本地 HTTPS 旁路抓包的可行性，并记录接口结构。

## 1. 环境与链路验证结果

- **系统环境**：Fedora 宿主机 + Fedora 45 Toolbx 容器（共享 `$HOME` 与宿主机网络命名空间）
- **微信客户端**：Flatpak `com.tencent.WeChat`（沙盒目录 `~/.var/app/com.tencent.WeChat`）
- **抓包工具**：项目内 `.venv` 安装的 `mitmproxy 12.3.1`（`mitmdump`），监听 `127.0.0.1:8080`
- **探测脚本**：`scripts/inspect_traffic.py`（仅记录请求路径、Query 键名与响应 JSON，输出到 `capture_logs/`）

### 关键踩坑与有效配置

1. **环境变量代理无效**：Flatpak `com.tencent.WeChat` 忽略 `HTTP_PROXY` / `HTTPS_PROXY` 环境变量；必须在**微信客户端内置代理设置**中配置 HTTP 代理 `127.0.0.1:8080`。
2. **证书信任方式**：小程序运行时忽略 `SSL_CERT_FILE` 环境变量（触发 `tls alert certificate unknown`）。在 Fedora 宿主机将本地 CA 加入系统信任库后立即生效：
   ```bash
   sudo cp .mitmproxy/mitmproxy-ca-cert.pem /etc/pki/ca-trust/source/anchors/mitmproxy-dlxy.crt
   sudo update-ca-trust
   ```
   *(撤销：`sudo rm /etc/pki/ca-trust/source/anchors/mitmproxy-dlxy.crt && sudo update-ca-trust`)*
3. **白名单过滤**：`mitmdump` 使用 `--allow-hosts` 仅解密业务域名，放行微信主域名与直连 IP，避免干扰微信正常登录与聊天：
   ```bash
   .venv/bin/mitmdump \
     --listen-host 127.0.0.1 --listen-port 8080 \
     --set confdir=.mitmproxy \
     --allow-hosts '^(.*\.)?(dolacc\.cn|dolacc\.com|yujianpay\.com|yujianweb\.cn)(:[0-9]+)?$' \
     -s scripts/inspect_traffic.py
   ```
4. **代理断连降级**：若 `mitmdump` 重启导致端口短暂不可用，微信内置代理会自动降级为直连，需要重新开关微信代理设置或重启微信。

---

## 2. 已捕获的核心接口与数据结构

主要涉及业务域名：`cdn5.dolacc.com`、`ltapi.dolacc.cn`、`alipro.dolacc.cn`、`wm.dolacc.com`。

| 接口 | 方法与路径 | Query 参数键 | 帖子正文 (`name`) | 评论 (`comments[*].name`) | 说明 |
| :--- | :--- | :--- | :--- | :--- | :--- |
| 时间线列表 | `GET cdn5.dolacc.com/index.php/api/Postlist/index` | `toId`, `scId`, `lastindex`, `freshKey` | **密文** | 无 | 返回 `data.posts[]`，除 `name` 外其余字段均为明文 |
| 帖子详情 | `GET cdn5.dolacc.com/index.php/api/wxPostv2/visitPostCdnpw` | `pId`, `nocache`, `orderType`, `freshkey` | **密文**（与列表一致） | **明文** | 返回 `data.postDtl` 及首批 `comments[]` |
| 分页评论 | `GET alipro.dolacc.cn/api/Wxpostv2/getCommentByPagev2` | `startid`, `pId`, `orderType` | — | **明文** | 返回 `data.comments[]` |
| 热门 Top10 | `GET cdn5.dolacc.com/index.php/api/wxPostv2/getTop10v3` | `scid` | **明文** | 无 | 返回 `data.top10[]`，含 `id`、`name`、`hots` |
| 话题列表 | `GET cdn5.dolacc.com/index.php/api/Wxpostv2/getAllv2Topic` | — | — | — | 明文话题分类 |

### 时间线单条帖子字段摘要（`Postlist/index`）

```json
{
  "id": 5840758,
  "name": "<Base64 密文，解码长度为 16 字节整数倍>",
  "user_id": 325830,
  "topic_id": 1,
  "myimages": "https://file.dolacc.com/...",
  "createtime": 1795797153,
  "updatetime": 1795797153,
  "hot": 3,
  "commentsum": 0,
  "zansum": 0,
  "ai_tags": "negative",
  "user": { "id": 325830, "nickname": "...", "avatar": "..." },
  "topic": { "id": 1, "name": "投稿" }
}
```

---

## 3. 当前阻塞点与工作区产物

- **阻塞点（已解决）**：`Postlist/index` 与 `wxPostv2/visitPostCdnpw` 中的帖子正文 `name` 字段经过应用层加密（Base64 编码、16 字节对齐密文）。已通过解密小程序包还原算法：AES-128-CBC，密钥 `IVIVIV_LUYILAFEI`，IV `XDXDXU_LUYILAFEI`，CryptoJS Pkcs7 填充。完整过程见 [`reverse-engineering.md`](./reverse-engineering.md)。
- **工作区相关文件**（均已加入 `.gitignore`）：
  - `scripts/inspect_traffic.py`：`mitmdump` 抓包日志脚本
  - `.venv/`：含 `mitmproxy` 的 Python 虚拟环境
  - `.mitmproxy/`：本地测试 CA 证书
  - `capture_logs/`：本次实验捕获的日志与原始 JSON 样本（含当前账号相关字段，注意勿外泄或提交）
