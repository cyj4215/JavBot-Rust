# 贡献指南

欢迎提交 Issue 与 Pull Request。参与开发前请先阅读 [AGENTS.md](AGENTS.md)、[docs/architecture.md](docs/architecture.md)、[docs/parity.md](docs/parity.md) 和 [spec/RULES.md](spec/RULES.md)。

## 开发环境

- Rust 1.89+（工作区使用 edition 2024，仓库通过 `rust-toolchain.toml` 固定 stable 工具链及 `rustfmt`/`clippy` 组件）。
- 本地可选 Docker 与 Docker Compose，用于验证容器镜像与健康检查。
- 建议使用 `make fmt`、`make clippy`、`make test` 或直接运行下方命令。

```bash
cp .env.example .env
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --workspace --release
```

## 提交前检查清单

- [ ] 新增或修改的行为有对应测试，且 `cargo test --workspace` 通过；
- [ ] `cargo fmt --all -- --check` 与 `cargo clippy --workspace --all-targets -- -D warnings` 无告警；
- [ ] 未提交 `.env`、`data/`、`*.db`、`*.key`、Token 或任何运行缓存；
- [ ] 修改配置、CLI、功能或持久化格式时，同步更新 `README.md`、`.env.example` 与 `docs/`；
- [ ] 保持 SQLite schema、`data/` 布局、回调 token 格式与 i18n key 的兼容契约（见 `AGENTS.md` 与 `docs/parity.md`）；
- [ ] 提交信息清晰描述变更原因与影响范围。

## 代码风格与范围

- 仅做与当前任务相关的修改，避免混入无关格式化或重构。
- 不把密钥、Token、代理凭据写入日志、`Debug` 输出或 CLI JSON。
- 外部数据源解析器变更时，请补充离线 HTML 解析测试，避免依赖实时网络。

安全问题请按 [SECURITY.md](SECURITY.md) 私下报告，不要创建公开 Issue。
