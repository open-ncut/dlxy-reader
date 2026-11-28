# dlxy-reader

读取哆啦校园「校圈」校园墙数据的 Rust 只读客户端库。

支持拉取时间线、帖子详情、评论、话题与热榜，库内自动解密帖子正文。

## 作为依赖引入

在下游项目的 `Cargo.toml` 中通过 Git 引用：

```toml
[dependencies]
dlxy-reader = { git = "https://github.com/open-ncut/dlxy-reader.git", branch = "main" }
```

## 快速开始

```rust
use dlxy_reader::{SyncConfig, XiaoquanClient};

fn main() -> dlxy_reader::Result<()> {
    let client = XiaoquanClient::new(SyncConfig::default())?;
    let posts = client.fetch()?;
    println!("fetched {} posts", posts.len());
    Ok(())
}
```

## 文档

- [库使用指南](docs/api.md) — 方法、配置与增量拉取
- [工作原理与边界](docs/how-it-works.md) — 请求链路、解密与注意事项
- [小程序逆向记录](docs/reverse-engineering.md) — 加密算法与接口字段分析

## 演示与开发

仓库内置了一个终端阅读器示例，用于演示库的能力和用法：

```bash
just demo --pages 2 --with-comments
```

常用开发命令：`just test` 测试、`just check` 检查格式与 Clippy、`just build` 构建。
