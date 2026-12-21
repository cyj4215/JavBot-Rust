# AGENTS.md

## Repo context

JavBot-Rust 是父项目 JavBot（Python）的纯 Rust 重写，保持 SQLite schema、`data/` 运行数据布局、回调 token 格式和用户可见交互语义兼容。运行 `cargo` 命令前确保在仓库根目录，Rust 1.89+（edition 2024）。

## Commands

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --workspace --release
cargo run -- serve
cargo run -- healthcheck
```

## Layout and invariants

- `crates/javbot-core` — 所有业务逻辑：`config`, `models`, `util`, `cache`, `callback`, `db`, `services`, `formatters`, `handlers`, `telegram`, `activity`, `image_cache`, `health`, `healthcheck`, `app`。
- `crates/javbot` — CLI：`serve`、`healthcheck`、`check-config`、`version`，加载 `.env` 并初始化 tracing。
- SQLite schema 位于 `db/mod.rs`，必须与 Python 原版 15 张表、索引、`COLLATE NOCASE` 和 `push_outbox.enqueued_at` 迁移兼容；不要随意改表名/列名/语义。
- SQLite 时间戳为 UTC 文本（`YYYY-MM-DD HH:MM:SS`），展示用 `util::timefmt` 按 `DISPLAY_TZ` 转换；日期专用串不按时区偏移。
- 回调 token：`prefix:8hexkey:16hex HMAC-SHA256(sig):unix_ts`；`secure_callback` 规则与密钥文件 `<CALLBACK_DB_PATH>.key`（32 字节、0600）不可破坏；旧 2 段 MD5 风格 token 必须拒绝；`favnow`/`unfavnow` 单次消费，其他 act 动作可重用。
- 明文 `nav:page:...` 仅用于无敏感数据的导航；`src,page,sort,limit` 键白名单不可放宽。
- 每用户只保留一个活动消息会话（`ActivityManager`）：同形态同聊天原地编辑，失败则发新删旧；文本编辑成功后清空 rank 选择状态，图片编辑不清空。
- 回调与导航格式、HTML 文本模板、截断长度和 i18n key 属于兼容契约；修改需同步测试和 `docs/parity.md`。
- 推送：全局 `PUSH_ENABLED` 门控、安静时段、SQLite outbox 租约（120s）、单次/汇总模式、无磁力待探查表与 TTL 清理必须保持；发送成功才确认并写入 `user_seen_works`。
- 外部站点：JavBus 直连抓取限速 0.5/s；JavDb 2s 串行 + Cloudflare 冷却 + curl 子进程兜底；MissAV 403 冷却 5 分钟；Sukebei 变体并行搜索；Wiki 1/s。
- 不把密钥、Token、代理凭据写入日志、`Debug` 输出或 CLI JSON。

## Documentation

修改功能、配置、CLI、接口或持久化格式时同步更新 `README.md`、`docs/` 与 `.env.example`；无影响则不凑文档。
