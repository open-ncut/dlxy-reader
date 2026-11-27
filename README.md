# dlxy-reader

读取「校圈」校园墙数据的 Rust 客户端库，附带终端阅读器（TUI）演示。  
只读拉取时间线、帖子详情、评论、话题和热榜，自动解密正文。

## 快速运行 TUI

```bash
just demo --pages 2 --with-comments
```

按键：`j`/`k` 移动或滚动，`Tab` 切左右栏，`q` 退出。  
参数：`--school-id`、`--topic-id`、`--pages`、`--with-comments`。

## 最简代码

```rust
use dlxy_reader::{SyncConfig, XiaoquanClient};

let client = XiaoquanClient::new(SyncConfig::default())?;
let posts = client.fetch()?;
```

常用开发命令：`just test`（测试）、`just check`（格式与 Clippy）、`just build`（构建）。

## 文档

- [库使用指南](docs/api.md) — 方法、配置与增量拉取
- [工作原理与边界](docs/how-it-works.md) — 请求链路、解密与注意事项
- 调研记录：[抓包实验](docs/capture-experiment.md) · [小程序逆向](docs/reverse-engineering.md)
