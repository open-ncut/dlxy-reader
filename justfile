# dlxy-reader task runner

set shell := ["bash", "-euo", "pipefail", "-c"]

# 默认列出所有可用命令
default:
    @just --list

# 开发模式构建
build:
    cargo build --all-targets

# Release 优化构建
release:
    cargo build --release --all-targets

# 运行单元测试
test:
    cargo test

# 代码格式检查与 Clippy 静态检查
check:
    cargo fmt --check
    cargo clippy --all-targets

# 格式化代码
fmt:
    cargo fmt

# 运行 TUI 演示（例如 just demo --pages 2 --with-comments）
demo *args:
    cargo run --example tui -- {{args}}

# 清理构建产物
clean:
    cargo clean
