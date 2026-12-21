# JavBot-Rust

JavBot-Rust 是一个纯 Rust 实现的 Telegram JAV 女优信息查询机器人：发送女优姓名或番号即可查询个人资料、作品与磁力链接，并支持收藏、排行榜/新人榜、新作推送、搜索历史、多语言和健康检查。

本项目是 JavBot（Python）的完整 Rust 重写，保持与 Python 版兼容的 SQLite schema（15 张表与索引）、`data/` 运行数据布局、回调 token 签名格式以及用户可见交互语义，可用于从旧版平滑迁移；迁移前请先备份数据库与 `data/` 目录。

> **说明**：项目仅提供与技术实现相关的功能，不托管、不内置任何第三方内容。使用者应遵守所在地区法律法规及 Telegram、各数据来源站点的服务条款。本项目面向 18 岁以上用户，请勿向未成年人提供或传播。

## 目录

- [功能特性](#功能特性)
- [系统要求](#系统要求)
- [快速开始](#快速开始)
- [Docker 部署](#docker-部署)
- [命令行接口](#命令行接口)
- [Bot 命令](#bot-命令)
- [配置说明](#配置说明)
- [数据目录与持久化](#数据目录与持久化)
- [项目结构](#项目结构)
- [开发与测试](#开发与测试)
- [文档与迁移说明](#文档与迁移说明)
- [贡献与安全](#贡献与安全)
- [许可](#许可)

## 功能特性

| 功能 | 说明 |
| --- | --- |
| 🔍 女优搜索 | 日文/中文/英文名、罗马音、繁简转换、别名与模糊匹配 |
| 📋 个人资料 | Wikipedia/Wikidata 简介、生日、身高、三围、罩杯与社媒链接 |
| 🎬 作品查询 | 最新作品、高分作品、封面、作品详情与系列订阅 |
| 🧲 磁力搜索 | `/search` `/magnet` `/m` 或直接发送番号；JavBus/MissAV/Sukebei 聚合，JavDb 兜底，按 info-hash 去重排序 |
| 🏆 热门与新人 | `/rank` 热门榜与 `/rookie` 新人榜；支持翻页、点按名字复制、群聊回复序号查询 |
| ⭐ 收藏管理 | `/fav` `/unfav` `/myfav` `/exportfav` `/favlatest`；轮播卡片、去重、导出 JSON |
| 📢 新作推送 | 收藏女优新作检查、系列新作、无磁力作品延迟探查、每日汇总、安静时段与 SQLite outbox 重试 |
| 📜 搜索历史 | `/history` 最近搜索记录一键重查 |
| 📊 使用统计 | `/stats` 全局使用数据 |
| 🌐 多语言 | 中文 / English / 日本語，默认跟随 Telegram 客户端语言 |
| 🔒 安全回调 | HMAC-SHA256 签名、单次/可重用动作令牌、7 天 TTL、JSON 回调存储持久化 |
| 🩺 运维能力 | `javbot healthcheck` 检查配置/SQLite/心跳；`/admin` 查看缓存、性能、数据源与错误报告 |

## 系统要求

- Rust **1.89+**（edition 2024，仓库通过 `rust-toolchain.toml` 选择 stable 工具链）
- 一个 Telegram Bot Token（通过 [@BotFather](https://t.me/BotFather) 创建）
- 可选：Docker 20.10+ 与 Docker Compose v2
- 本地运行时部分 JavDb 抓取在 TLS 指纹受限时会调用系统 `curl`；若需该兜底能力，请确保容器或宿主机已安装 `curl`（官方 Docker 镜像已包含）
- Linux/macOS 推荐；Windows 下建议使用 WSL2 或 Docker

## 快速开始

```bash
# 1. 获取代码并进入项目根目录
git clone <your-repo-url> JavBot-Rust
cd JavBot-Rust

# 2. 准备配置，至少填写 TELEGRAM_BOT_TOKEN
cp .env.example .env

# 3. 构建并启动
cargo build --workspace --release
cargo run --release -- serve
```

首次启动会在当前工作目录创建 `data/javbot.db`、`data/callbacks.json` 与 `data/callbacks.json.key`、`data/covers/`、`data/cache/` 和 `data/heartbeat`，无需手动初始化数据库。

启动前可用 `javbot check-config` 检查环境变量，配置合法时输出 `config ok` 并退出 0；`javbot check-config --json` 会输出脱敏后的配置 JSON，不会包含 Token 或代理凭据。

### 从 Python 版迁移

1. 停止旧版服务并完整备份旧项目的 `data/` 目录及 `.env`。
2. 将旧 `.env` 中的配置迁移到本项目 `.env`，按 [.env.example](.env.example) 补齐新增或改名的可选变量。
3. 将旧 `data/` 放置到新项目对应工作目录；如原部署使用自定义 `SQLITE_PATH`、`CALLBACK_DB_PATH` 或 `COVER_CACHE_DIR`，保持路径一致即可复用原数据库与回调文件。
4. 启动新版后运行 `javbot healthcheck` 确认配置、SQLite 与心跳正常。

## Docker 部署

```bash
cp .env.example .env
# 编辑 .env，至少填写 TELEGRAM_BOT_TOKEN
docker compose up -d --build
docker compose logs -f
docker compose exec javbot javbot healthcheck
```

说明：

- 容器以 UID/GID `10001:10001` 的非 root 用户运行；
- 数据目录挂载到 `./data:/app/data`，容器内相关路径已通过环境变量指向 `/app/data`；
- 镜像内置 `HEALTHCHECK`，默认执行 `javbot healthcheck`；
- 停止服务使用 `docker compose down`，如需同时清理数据卷请先确认已备份数据。

## 命令行接口

```bash
javbot serve                        # 启动 Bot（长轮询 + 后台任务）
javbot healthcheck                  # 检查配置/SQLite/心跳；健康退出 0，否则退出 1
javbot check-config                 # 校验环境变量
javbot check-config --json          # 输出脱敏配置 JSON
javbot version                      # 输出版本
javbot --env-file /dev/null serve   # 忽略本地 .env（仍读取进程环境变量）
```

`healthcheck` 返回 `ok` 的条件是：配置合法、SQLite 可读且 `users`/`profile_cache` 表可用、心跳文件（默认 `data/heartbeat`，由 `serve` 每 30 秒刷新）不超过 180 秒。错误信息包括 `config error: ...`、`sqlite unavailable` 和 `heartbeat stale`。

## Bot 命令

| 命令 | 参数 | 说明 |
| --- | --- | --- |
| `/start` | - | 主菜单 |
| `/help` | - | 帮助 |
| `/s` | `<名称>` | 搜索女优资料 |
| `/search` `/magnet` `/m` | `<番号/关键词>` | 搜索磁力链接，可附加 `1080p 中字 mkv` 等过滤词 |
| `/rank` | `[数量] [页码]` | 热门女优榜（最多 100 条） |
| `/rookie` | `[数量] [页码]` | 近期出道女优 |
| `/fav` | `<女优名>[,;；...]` | 批量收藏 |
| `/unfav` | `<女优名>[,;；...]` | 批量取消收藏 |
| `/myfav` | `[date|name|recent]` | 收藏轮播 |
| `/favlatest` | - | 收藏女优最新作品 |
| `/exportfav` | - | 导出收藏为 JSON 文件 |
| `/push` | `[on|digest|off]` | 新作推送模式 |
| `/history` | `[页码]` | 最近搜索历史 |
| `/stats` | - | 使用统计 |
| `/language` | `[zh_CN|en_US|ja_JP]` | 切换界面语言 |
| `/admin` | - | 健康报告（仅 `ADMIN_USER_ID`，私聊） |

直接发送女优名会走资料搜索；发送番号（如 `SSIS-123`）会走磁力搜索。在 `/rank` 榜单消息下直接回复序号（群聊需回复榜单主消息）可查看对应女优。

## 配置说明

所有配置均通过环境变量读取，完整模板见 [.env.example](.env.example)。布尔值中 `0` 或 `false` 视为关闭，其余非空值视为开启；整数项输入非法会在启动时直接报配置错误。

### 基础与安全

| 变量 | 默认值 | 说明 |
| --- | --- | --- |
| `TELEGRAM_BOT_TOKEN` | **必填** | Telegram Bot Token |
| `HTTP_PROXY` | 空 | 可选 HTTP 代理，例如 `http://host.docker.internal:7890` |
| `SQLITE_PATH` | `data/javbot.db` | SQLite 数据库文件路径 |
| `ALLOWED_USER_IDS` | 空 | 允许使用的 Telegram 用户 ID，逗号分隔；为空表示不限制 |
| `ADMIN_USER_ID` | 空 | 管理员用户 ID，接收启动消息与报告，并可使用 `/admin` |
| `DISPLAY_TZ` | `Asia/Tokyo` | 展示时区（数据库中时间戳始终以 UTC 保存） |
| `I18N_DEFAULT_LANGUAGE` | `zh_CN` | 默认界面语言：`zh_CN` / `en_US` / `ja_JP` |
| `LOG_LEVEL` | `INFO` | 日志级别：`DEBUG` / `INFO` / `WARNING` / `ERROR` |
| `UNCENSORED` | `0` | 是否包含无码内容（`1` 开启） |
| `PERF_SLOW_MS` | `1500` | 交互耗时告警阈值（毫秒） |

### 存储路径

| 变量 | 默认值 | 说明 |
| --- | --- | --- |
| `CALLBACK_DB_PATH` | `data/callbacks.json` | 回调存储路径；对应签名密钥位于 `<路径>.key`（32 字节，权限 `0600`） |
| `COVER_CACHE_DIR` | `data/covers` | 封面磁盘缓存目录 |
| `COVER_CACHE_MAX_MB` | `256` | 封面磁盘缓存上限（MB） |
| `CACHE_DIR` | `data/cache` | 业务 JSON 缓存目录；兼容旧变量 `JAVBOT_CACHE_DIR` |
| `HEALTHCHECK_HEARTBEAT` | `data/heartbeat` | `serve` 写入、`healthcheck` 校验的心跳文件 |

### 查询与排行榜

| 变量 | 默认值 | 说明 |
| --- | --- | --- |
| `LATEST_LIMIT` | `5` | 资料页展示的最新作品数 |
| `TOP_LIMIT` | `5` | 资料页展示的高分作品数 |
| `SEND_LATEST_COVERS` | `1` | 是否发送最新作品封面 |
| `LATEST_COVER_LIMIT` | `3` | 最新作品封面数量上限 |
| `MAGNET_LIMIT` | `5` | 磁力结果数量上限 |
| `MAGNET_TIMEOUT` | `20` | 磁力查询超时（秒） |
| `MAGNET_SOURCE_TIMEOUT` | `8` | 单个磁力来源超时（秒） |
| `MAGNET_TOTAL_TIMEOUT` | `18` | 磁力聚合总超时（秒） |
| `MAGNET_STALE_TTL` | `86400` | 陈旧缓存可用时长（秒） |
| `MAGNET_CACHE_TTL` | `300` | 磁力结果缓存时长（秒） |
| `PROFILE_CACHE_TTL` | `1800` | 资料卡缓存时长（秒） |
| `RANK_LIMIT_DEFAULT` | `20` | 榜单默认数量 |
| `RANK_PAGE_DEFAULT` | `1` | 榜单默认页码 |
| `RANK_FEATURE_AVATARS` | `0` | 是否在榜单中附带头像 |
| `RANK_AVATAR_LIMIT` | `3` | 每页附带头像数量上限 |
| `RANK_CACHE_TTL` | `900` | 榜单缓存时长（秒） |

### 推送与安静时段

| 变量 | 默认值 | 说明 |
| --- | --- | --- |
| `PUSH_ENABLED` | `1` | 全局推送开关 |
| `PUSH_CHECK_INTERVAL` | `3600` | 新作检查间隔（秒） |
| `PUSH_BATCH_DELAY` | `5` | 批量发送延迟（秒） |
| `PUSH_DIGEST_ENABLED` | `1` | 是否启用每日汇总推送 |
| `PUSH_DIGEST_INTERVAL` | `86400` | 汇总推送间隔（秒） |
| `PUSH_MAGNET_CHECK_INTERVAL` | `14400` | 无磁力作品延迟探查间隔（秒） |
| `PUSH_MAGNET_WATCH_TTL` | `604800` | 待探查作品保留时长（秒） |
| `PUSH_QUIET_ENABLED` | `1` | 是否启用安静时段 |
| `PUSH_QUIET_START` | `23` | 安静时段开始小时（展示时区，含） |
| `PUSH_QUIET_END` | `8` | 安静时段结束小时（展示时区，不含） |

## 数据目录与持久化

运行时默认生成在项目工作目录的 `data/` 下（均已被 `.gitignore` 忽略，不应提交到 Git）：

```text
data/
├── javbot.db              # SQLite 数据库（15 张兼容表）
├── callbacks.json         # 回调状态
├── callbacks.json.key     # HMAC 签名密钥（0600）
├── heartbeat              # serve 心跳
├── covers/                # 封面磁盘缓存
└── cache/                 # 业务 JSON 缓存
```

备份或迁移时请同时保留数据库、回调文件及密钥；不要将 `.env`、`data/`、`*.db` 或 `*.key` 提交到公开仓库。

## 项目结构

```text
.
├── Cargo.toml                  # Cargo workspace 与统一依赖版本
├── Cargo.lock
├── crates/
│   ├── javbot-core/            # 业务库
│   │   ├── src/
│   │   │   ├── config.rs       # 环境变量与 BotConfig
│   │   │   ├── models.rs       # 数据模型
│   │   │   ├── util/           # 番号、导航、时区、文本/HTML、性能工具
│   │   │   ├── cache.rs        # TTL 缓存
│   │   │   ├── callback.rs     # HMAC 回调签名与存储
│   │   │   ├── rate_limiter.rs # 外部请求限速
│   │   │   ├── navigation.rs   # 导航状态辅助
│   │   │   ├── db/             # SQLite schema、收藏/推送、搜索缓存
│   │   │   ├── services/       # i18n、HTTP、外部数据源、聚合与 Resolver
│   │   │   ├── formatters/     # 资料/作品/磁力/收藏/排行/推送 HTML 与键盘
│   │   │   ├── handlers/       # 命令、回调路由与各功能处理器
│   │   │   ├── telegram/       # Telegram Bot API 客户端与类型
│   │   │   └── activity.rs / image_cache.rs / health.rs / healthcheck.rs / app.rs
│   │   ├── locales/            # zh_CN / en_US / ja_JP 翻译 JSON
│   │   ├── examples/           # live_probe.rs 联网/真实 API 探测工具
│   │   └── tests/              # foundation 与 mock Telegram 入站 E2E 测试
│   └── javbot/                 # 可执行文件（serve/healthcheck/check-config/version）
├── docs/                       # 架构与迁移验证文档
├── spec/                       # rust-anything spec-first 项目说明与验收用例
├── .github/workflows/ci.yml    # CI：fmt、clippy、test、release build
├── Dockerfile
├── docker-compose.yml
├── Makefile
└── .env.example
```

## 开发与测试

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --workspace --release
```

也可以通过 `make fmt`、`make clippy`、`make test`、`make build` 执行对应任务。

### 测试范围

- 离线单元测试与集成测试：纯函数、数据库、回调签名、TTL 缓存、HTML 格式化/解析、i18n；
- `tests/inbound_e2e.rs` 使用本地 mock Telegram API 覆盖入站命令与回调全链路；
- 自动化测试不依赖真实 Telegram 帐号或外部站点。

### 联网探测（可选）

`crates/javbot-core/examples/live_probe.rs` 用于在真实网络与真实 Telegram Bot API 下做手动冒烟探测：

```bash
TELEGRAM_BOT_TOKEN=... ADMIN_USER_ID=... \
PROBE_TELEGRAM=1 PROBE_QUERY=三上悠亚 PROBE_MAGNET_CODE=SSIS-123 \
cargo run -p javbot-core --example live_probe
```

可选变量：`PROBE_CHAT_ID`（覆盖 `ADMIN_USER_ID`）、`PROBE_IMAGE_FILE`（发送本地图片）、`PROBE_QUERY`（资料查询词）、`PROBE_MAGNET_CODE`（磁力查询番号）。该示例会访问真实网络并写入本地缓存。

## 文档与迁移说明

- [docs/architecture.md](docs/architecture.md)：分层架构、数据流、持久化结构、后台任务与外部数据源。
- [docs/parity.md](docs/parity.md)：与 Python 原版的兼容范围、实现差异及已执行的验证记录。
- [spec/SPEC.md](spec/SPEC.md)：rust-anything spec-first 的输入/输出/错误范围说明。
- [AGENTS.md](AGENTS.md)：仓库开发约束与兼容性不变量。
- [CONTRIBUTING.md](CONTRIBUTING.md)：贡献流程、开发命令与提交检查清单。
- [SECURITY.md](SECURITY.md)：漏洞报告渠道与部署加固建议。

## 贡献与安全

欢迎提交 Issue 与 Pull Request；提交前请阅读 [CONTRIBUTING.md](CONTRIBUTING.md) 并确保本地检查全部通过。安全漏洞请按 [SECURITY.md](SECURITY.md) 私下报告，不要在公开 Issue 中披露凭据或可利用细节。

## 许可

本项目基于 [MIT License](LICENSE) 开源。
