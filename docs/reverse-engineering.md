# 校圈小程序软件包逆向记录

> 记录日期：2026-11-28  
> 目标：从微信小程序安装包中还原「校圈」的接口路由、鉴权方式与帖子正文加密算法，打通「抓包 → 解密 → 导入 dlxy」的完整链路。  
> 范围：仅分析本机已安装、本人账号可正常访问的小程序，只做只读接口还原；不涉及绕过登录、批量注册、自动发布或签到。

## 1. 小程序包定位

微信 Linux Flatpak 版将小程序包放在用户目录下：

```text
~/.var/app/com.tencent.WeChat/.xwechat/radium/users/<user-hash>/applet/packages/<appid>/<version>/
```

本次目标：

| 项目 | 值 |
| :--- | :--- |
| AppID | `wx9ddd73d26fdbacba` |
| 包版本 | `515` |
| 主包 | `__APP__.wxapkg`（约 3.6 MB） |
| 分包 | `_pages_meet_.wxapkg`、`_pages_newPost_.wxapkg` |
| 公共库 | `applet/publicLib/1680/publicLib.wxapkg` |

三个业务包的头部都是 `V1MMWX`，即 PC 微信 4.x 的加密容器；公共库为普通 `wxapkg`。

## 2. 解开 V1MMWX 容器

### 2.1 容器结构

```text
"V1MMWX" (6B) | AES-256-CBC 密文 (1024B) | 单字节 XOR 密文 (剩余全部)
```

### 2.2 参数推导

技能包自带的 `UnpackMiniApp.exe` 是 .NET 程序。用 `dnfile` + `dncil` 导出 `DecryptCore::Decrypt` 的 IL 后，可还原出：

| 参数 | 值 |
| :--- | :--- |
| KDF | PBKDF2-HMAC-SHA1 |
| 口令 | AppID（如 `wx9ddd73d26fdbacba`） |
| Salt | `saltiest` |
| 迭代次数 | 1000 |
| 派生长度 | 32 字节 |
| 加密算法 | AES-256-CBC |
| IV | `the iv: 16 bytes`（16 字节字面量） |
| XOR 密钥 | `ord(AppID[-2])`（AppID 倒数第二个字符的 ASCII 码） |

### 2.3 解密步骤

```python
key = pbkdf2_hmac("sha1", appid.encode(), b"saltiest", 1000, 32)
head = AES_CBC_decrypt(key, b"the iv: 16 bytes", data[6:1030])
xor_key = ord(appid[-2])
tail = bytes(b ^ xor_key for b in data[1030:])
plain = head[:1023] + tail   # 参考实现丢弃第 1024 字节
```

> 注意：参考实现只写入解密结果的前 **1023** 字节，然后从原文件偏移 **1030** 开始 XOR 拼接。若保留 1024 字节，解包索引仍能解析，但包体末尾会多出一个字节；以 1023 为准。

解密后的包以 `0xBE` 开头，随后是标准 `wxapkg` 结构：

```text
0xBE | info1(4B) | indexLength(4B, BE) | bodyLength(4B, BE) | 0xED | fileCount(4B) | 索引项...
索引项 = nameLength(4B) | name(UTF-8) | offset(4B) | size(4B)
```

### 2.4 复现命令

仓库内已提供不依赖 Windows 的脚本：

```bash
# 解密 + 解包
python scripts/wxapkg.py all \
  ~/.var/app/com.tencent.WeChat/.xwechat/radium/users/<hash>/applet/packages/wx9ddd73d26fdbacba/515/__APP__.wxapkg \
  /tmp/wx_reverse/__APP__ \
  --appid wx9ddd73d26fdbacba

# 也可分步执行
python scripts/wxapkg.py decrypt in.wxapkg out.wxapkg --appid wx9ddd73d26fdbacba
python scripts/wxapkg.py unpack  out.wxapkg ./unpacked
```

解包结果：

```text
app-config.json          # 页面、分包、权限配置
app-service.js           # 业务逻辑（约 1.3 MB，未混淆但已压缩）
app-wxss.js              # 样式
pages/ components/       # 页面与组件
__plugin__/              # 插件
```

## 3. 关键源码位置

`app-service.js` 以 `define("模块名", function(...){...})` 的形式组织，直接按模块名检索即可：

| 模块 | 作用 |
| :--- | :--- |
| `utils/config.js` | 域名、全部接口路径常量 |
| `utils/api.js` | 统一请求封装、CDN/主站/WM 路由选择、请求头 |
| `utils/ase.js` | 帖子正文 AES 加解密 |
| `utils/crypto-aes.js` | 内置 CryptoJS AES 实现 |
| `pages/index`、`components/...` | 时间线、详情页调用解密的位置 |

搜索示例：

```bash
grep -o 'define("utils/ase.js".\{0,600\}' app-service.js
```

## 4. 接口层还原

### 4.1 域名与兜底

`utils/config.js` 中的配置：

```js
host:     "https://luntan.jishangkj.cn/api"   // 兜底域名
mainhost: "https://ltapi.dolacc.com/api"      // 主 API
pichost:  "https://luntan.dolacc.com/api"
```

实际请求地址由 `utils/api.js` 中的 `l()` 函数决定：

1. **CDN 白名单**：命中以下前缀时走 `https://cdn5.dolacc.com/index.php/api + path`
   - `/wxPostv2/visitPostCdn`
   - `/getPostsCdn`
   - `/Postlist/index`
   - `/getDteailBannerList`
   - `/xuanKe/search`
   - `/xuanKe/detailv2`
   - `/wxPostv2/getTop10v3`
   - `/Wxuser/getAllSchools`
   - `/wxPost/getAllTopic`
   - `/Hotyouhui/getNewsv2`
   - `/wxPost/getTop10history`
   - `/Wxpostv2/getAllv2Topic`
2. **WM 映射**：命中映射表时走 `https://wm.dolacc.com`，并替换路径
   - `/wxUser/getHomeFreshkey` → `/user/getHomeFreshkey`
   - `/wxUser/countNewMessagev5` → `/user/countNewMessagev5`
   - `/wxPostv3/visitPostThird` → `/user/visitPostThird`
   - `/Wxpostv3/getMetaInfo` → `/user/getMetaInfov2`
   - `/Addispatch/dispatch` → `/addispatch/dispatch` 等
3. **`/status/getdb`**：走 `host + path`
4. **其他**：走 `mainhost + path`

### 4.2 请求头与鉴权

```js
header: {
  "Content-Type": "application/json; charset=UTF-8",
  "x-token": "x-token",                    // 固定占位
  token: wx.getStorageSync("skey")         // 登录态
}
```

- 登录接口：`POST /Wxuser/login`，成功后保存 `skey`。
- 只读时间线在未登录时也可能返回数据，但登录后才有 `skey` 对应的个性化字段（点赞、收藏、消息等）。
- 未发现额外的请求签名、时间戳或 nonce；抓包中的 `t` / `freshKey` 是缓存参数，不是签名。

### 4.3 与阅读相关的核心接口

| 接口 | 实际地址 | 参数 | 说明 |
| :--- | :--- | :--- | :--- |
| 时间线 | `cdn5.dolacc.com/index.php/api/Postlist/index` | `toId`、`scId`、`lastindex`、`freshKey` | `data.posts[]`，`name` **加密** |
| 帖子详情 | `cdn5.dolacc.com/index.php/api/wxPostv2/visitPostCdnpw` | `pId`、`nocache`、`orderType`、`freshkey` | `data.postDtl.name` **加密**；`postDtl.comments[]` 明文 |
| 分页评论 | `alipro.dolacc.cn/api/Wxpostv2/getCommentByPagev2` | `startid`、`pId`、`orderType` | `data.comments[].name` 明文 |
| 热门 Top10 | `cdn5.dolacc.com/index.php/api/wxPostv2/getTop10v3` | `scid` | `data.top10[].name` 明文 |
| 话题列表 | `cdn5.dolacc.com/index.php/api/Wxpostv2/getAllv2Topic` | `schoolid`、`t` | `data.topics[]` 明文 |
| 首页 freshKey | `wm.dolacc.com/user/getHomeFreshkey` | `toId`、`scId`、`pageSize`、`lastindex`、`keyword` | 下拉刷新令牌 |
| 帖子 freshKey | `wm.dolacc.com/user/getFreshkey` | `id` | 单帖刷新令牌 |

`scId` 是学校 ID（本次抓包为 `12`，北方工业大学）；`toId` 在时间线中与板块/筛选相关。

## 5. 帖子正文加密（已还原并验证）

### 5.1 算法

`utils/ase.js`：

```js
key = CryptoJS.enc.Utf8.parse("IVIVIV_LUYILAFEI")   // 16 字节 → AES-128
iv  = CryptoJS.enc.Utf8.parse("XDXDXU_LUYILAFEI")   // 16 字节
plain = AES-CBC-Pkcs7-decrypt(Base64.decode(cipher), key, iv)
```

等价 Python：

```python
key = b"IVIVIV_LUYILAFEI"
iv  = b"XDXDXU_LUYILAFEI"
plain = unpad(AES.new(key, AES.MODE_CBC, iv).decrypt(base64.b64decode(name)), 16)
```

### 5.2 验证结果

对 `Postlist/index` 捕获的 11 条帖子逐条解密，11/11 成功；同一帖子在列表与详情中的密文一致，解密结果一致。评论、昵称、图片、时间戳等字段均为明文，无需二次解密。

加密只覆盖帖子正文 `name`。`wxPostv2/getTop10v3`、`Wxpostv2/getAllv2Topic`、`Wxpostv2/getCommentByPagev2` 返回的 `name` 都是明文，不能无差别套用解密。

### 5.3 数据映射

| 接口字段 | dlxy `Post` 字段 |
| :--- | :--- |
| `id` | `id` |
| `name`（解密后） | `content` |
| `user.nickname` | `author` |
| `topic.name` | `title` / `tags[0]` |
| `myimages`（逗号分隔或数组） | `images` |
| `createtime` | `created_at` |
| `comments[].name` | `comments[].content` |
| `comments[].username` | `comments[].author` |

## 6. 已打通的链路

```text
微信小程序
  │  mitmproxy（.mitmproxy CA 已加入系统信任库）
  ▼
capture_logs/json/*.json
  │  scripts/decode_capture.py（AES 解密 + 帖子/评论合并）
  ▼
posts.jsonl
  │  dlxy import
  ▼
~/.local/share/dlxy-reader/posts.db → dlxy search / dlxy tui
```

复现：

```bash
# 1. 抓包（见 docs/capture-experiment.md）
# 2. 把捕获结果转换为可导入 JSONL
.venv/bin/python scripts/decode_capture.py --out /tmp/captured_posts.jsonl

# 3. 导入并检索
cargo run -- --db /tmp/dlxy.db import /tmp/captured_posts.jsonl
cargo run -- --db /tmp/dlxy.db stats
cargo run -- --db /tmp/dlxy.db search 关键词
```

本次样本转换结果：11 条帖子、207 条评论，全部成功导入。

## 7. 仍未覆盖 / 边界

1. **登录态**：`skey` 只存在于小程序本地存储，抓包脚本刻意没有记录请求头与 Query 值。若要直接请求接口而不是依赖抓包，需要用户自行提供自己的 `skey`，不应把他人 token 写入仓库。
2. **写操作**：发帖、评论、点赞、收藏、支付等接口只做了路径梳理，未实现、也未验证，脚本保持只读。
3. **其他分包**：`_pages_meet_`、`_pages_newPost_` 已能解密解包，但本次只深入了时间线/详情/评论链路。
4. **接口易变**：`config.js` 中的路径与域名可能随版本变化；升级小程序后应重新解包核对。
5. **合规**：抓包样本含账号相关字段与用户内容，`capture_logs/` 已在 `.gitignore` 中；不要提交、外传或用于批量采集。

## 8. 产物索引

| 文件 | 说明 |
| :--- | :--- |
| `scripts/wxapkg.py` | V1MMWX 解密 + wxapkg 解包（Linux 可用） |
| `scripts/decode_capture.py` | 捕获响应解密、帖子/评论合并、导出 dlxy JSONL |
| `scripts/inspect_traffic.py` | mitmdump 抓包 addon |
| `docs/capture-experiment.md` | 抓包环境与证书配置 |
| `capture_logs/` | 本地抓包样本（已忽略，勿提交） |
