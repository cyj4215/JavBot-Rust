# JavBot-Rust

JavBot-Rust 是一个纯 Rust 实现的 Telegram JAV 女优信息查询机器人：发送女优姓名查询个人资料与作品，磁力链接作为作品卡片上的动作出现；支持收藏、排行榜/新人榜、新作推送、系列订阅、搜索历史、多语言和健康检查。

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
| 📋 个人资料 | Wikipedia/Wikidata 简介、生日、身高、三围、罩杯、履历与社媒账号；社媒以「平台 + 可见 handle/链接」直接写在资料与收藏卡正文 |
| 🎬 作品查询 | 最新作品、高分作品、封面、作品详情与系列订阅；`/series` 页可从 JavDb 公开系列目录按每页 6 项的连续窗口发现选项并订阅（覆盖 JavDb 每页 60 项），作品详情也会显示系列名与订阅按钮 |
| 🧲 磁力入口 | 不再单独开放磁力搜索：在作品卡片、作品列表、新作推送、每日汇总或 3 日收藏报告点「磁力 番号」；JavBus/MissAV/Sukebei 聚合，JavDb 兜底，按 info-hash 去重排序 |
| 🏆 热门与新人 | `/rank` 热门榜与 `/rookie` 新人榜；默认附带头像照片卡与「查看资料」按钮，新人榜展示出道日与作品数；支持翻页、跨榜切换与群聊回复序号查询 |
| ⭐ 收藏管理 | `/fav` `/unfav` `/myfav` `/exportfav` `/favlatest`；`/myfav` 进入收藏目录页（每页 10 位、全局编号、数字按钮打开收藏卡），支持收藏内搜索（按名字/别名/昵称本地匹配，不触网、不写搜索历史）；轮播卡片、去重、导出 JSON；收藏新作结束后提供重新查询、返回收藏与主菜单 |
| 📢 新作推送 | 收藏女优新作检查、系列新作、无磁力作品延迟探查、安静时段与 SQLite outbox 重试 |
| 🗂 周期报告 | 每日汇总：收藏女优与系列订阅的新作索引（日期与对象数摘要、`01` 分组、作品行、两列磁力按钮，不贴原始磁力串）；3 日收藏报告：近 3 日新作优先、其余收藏点名、无新作用最近作品兜底，带原始磁力之外的磁力状态、上限/省略说明与下一步按钮 |
| 📜 搜索历史 | `/history` 最近搜索记录一键重查 |
| 📊 使用统计 | `/stats` 全局使用数据 |
| 🌐 多语言 | 中文 / English / 日本語，默认跟随 Telegram 客户端语言 |
| 🔒 安全回调 | HMAC-SHA256 签名、单次/可重用动作令牌、7 天 TTL、JSON 回调存储持久化 |
| 🩺 运维能力 | `javbot healthcheck` 检查配置/SQLite/心跳；`/admin` 查看缓存、性能、数据源与错误报告 |
| 🧭 交互界面 | v3「Telegram 原生卡片」：纯展示文字卡走 Rich Messages（标题先行 `<h3>` + 导语/内容 + `<footer>` 小字，帮助与长列表用 `<details>` 折叠，统计用两列表格）；含可复制字段（人名/番号/磁力串/日志）的卡片走普通 HTML（`sendMessage` HTML / 照片 caption，≤1024 字符），Rich 卡片不放 `<code>`；每张卡标题/标签前 1 个三语一致的语义 emoji，不用于返回/主菜单/翻页等导航按钮；按钮带 `primary`/`success`/`danger` 语义色与 `disabled` 选中态，长耗时操作前显示 typing；主菜单为搜索女优/发现/收藏/设置四个模块入口 |

## 系统要求

- Rust **1.89+**（edition 2024，仓库通过 `rust-toolchain.toml` 选择 stable 工具链）
- 一个 Telegram Bot Token（通过 [@BotFather](https://t.me/BotFather) 创建）
- 可选：Docker 20.10+ 与 Docker Compose v2
- 本地运行时部分 JavDb 抓取在 TLS 指纹受限时会调用 `curl`；若 PATH 中存在 `curl-impersonate-chrome` / `curl-impersonate` / `curl_chrome116` 会优先使用，否则回退系统 `curl`（官方 Docker 镜像已包含 `curl`）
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

如果数据仍在旧版 MySQL 8 中，可先用 CLI 生成新的 SQLite 文件（不会覆盖已存在的目标文件，并校验行数/外键/完整性）：

```bash
javbot migrate-mysql-to-sqlite data/javbot.db -- \
  docker exec -i <mysql容器> sh -c \
  'MYSQL_PWD="$MYSQL_PASSWORD" exec mysql -u "$MYSQL_USER" "$MYSQL_DATABASE" "$@"' mysql
```

如需把旧版 SQLite 收藏数据回写 MySQL，可使用 `javbot migrate-sqlite-to-mysql <sqlite文件> -- <mysql客户端命令>`（会创建旧版表并输出各表行数）。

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
javbot migrate-mysql-to-sqlite <目标.db> -- <mysql客户端命令>  # 旧 MySQL 导入新 SQLite
javbot migrate-sqlite-to-mysql <源.db> -- <mysql客户端命令>    # 旧 SQLite 收藏数据迁移到 MySQL
javbot --env-file /dev/null serve   # 忽略本地 .env（仍读取进程环境变量）
```

`healthcheck` 返回 `ok` 的条件是：配置合法、SQLite 可读且 `users`/`profile_cache` 表可用、心跳文件（默认 `data/heartbeat`，由 `serve` 每 30 秒刷新）不超过 180 秒。错误信息包括 `config error: ...`、`sqlite unavailable` 和 `heartbeat stale`。

## Bot 命令

| 命令 | 参数 | 说明 |
| --- | --- | --- |
| `/start` | - | 主菜单 |
| `/help` | - | 帮助 |
| `/s` | `<名称>` | 搜索女优资料 |
| `/search` `/magnet` `/m` | `<番号/关键词>` | 兼容入口：不再执行独立搜索，返回指向作品卡片磁力按钮的引导卡 |
| `/rank` | `[数量] [页码]` | 热门女优榜（最多 100 条） |
| `/rookie` | `[数量] [页码]` | 近期出道女优 |
| `/fav` | `<女优名>[,;；...]` | 批量收藏 |
| `/unfav` | `<女优名>[,;；...]` | 批量取消收藏 |
| `/myfav` | `[date|name|recent]` | 收藏目录页（每页 10 位；数字按钮打开收藏卡；旧 `favlist` 回调仍为收藏卡轮播） |
| `/favlatest` | - | 收藏女优最新作品 |
| `/series` | - | 发现、查看并取消系列订阅（选项来自 JavDb 公开系列目录） |
| `/exportfav` | - | 导出收藏为 JSON 文件 |
| `/push` | `[on|digest|off]` | 新作推送模式 |
| `/history` | `[页码]` | 最近搜索历史 |
| `/stats` | - | 使用统计 |
| `/language` | `[zh_CN|en_US|ja_JP]` | 切换界面语言 |
| `/admin` | - | 健康报告（仅 `ADMIN_USER_ID`，私聊） |

直接发送女优名会走资料搜索；发送番号（如 `SSIS-123`）不再自动搜磁力，只返回引导卡。磁力入口在女优资料 →「最新作品」、作品列表、新作推送、每日汇总与 3 日收藏报告的「磁力 番号」按钮。在 `/rank` 榜单消息下直接回复序号（群聊需回复榜单主消息）可查看对应女优。

### 界面与导航

- **视觉语言（v3，2026-12-26）**：每张卡片标题先行——纯展示文字卡片用 Rich Messages（`<h3>` 标题 + 导语/内容 `<p>` + 最多一块 `<footer>` 小字），照片卡片 caption 与含可复制字段（人名/番号/磁力串/日志）的卡片用普通 HTML（`<b>` 标题，caption ≤1024 字符，超限回退文本），Rich 卡片内不放 `<code>` 制造可复制假象；`01` 编号条目保留，分隔以留白为主。每张卡片标题 / 元信息标签 / 状态行前放 1 个语义 emoji（🏆 热门 / 🌱 新人 / 🧲 磁力 / 👩 女优 / 🎬 作品 / 📺 系列 / ⭐ 收藏 / 📬 推送汇总 / 📋 报告 / 🕘 历史 / ⚙️ 设置 / 📖 帮助 / 📊 统计 / 🔍 搜索 / 🆔 番号 / 📅 日期 / ❌ 无结果 / ⚠️ 失败 / 💡 提示 / 🔄 重试 等，三语一致，不用于返回/主菜单/翻页等导航按钮，对照表见 `DESIGN.md`）。帮助命令分组与长列表用 `<details>` 折叠，统计用两列表格；主行动用 `primary`（每屏最多 1 个）、正向/激活状态用 `success`、移除类用 `danger` 且单独成行，当前选中项用 `disabled`（不可点击）。长耗时网络操作前会发送 typing 状态；启动时按三语设置机器人短描述与描述。设计依据见 [docs/ui-redesign-v3.md](docs/ui-redesign-v3.md)，完整规则见 [DESIGN.md](DESIGN.md)。
- **主菜单**：`/start` 为 2×2 四入口：搜索女优 / 发现、收藏 / 设置。主菜单不再罗列全部功能，具体动作由所在页面承担。
- **发现页**：只放热门榜与新人榜；热门榜默认发送带「查看资料」按钮的头像照片卡，新人榜显示出道日与作品数并同样支持头像卡；两个榜单可互相切换。
- **收藏页**：聚合我的收藏、收藏新作、搜索收藏、系列订阅、导出收藏（3 行：我的收藏/收藏新作、搜索收藏/系列订阅、导出收藏/主菜单）；收藏新作结束后提供「重新查询 / 返回收藏 / 主菜单」等返回选项。
- **收藏目录与收藏内搜索**：「我的收藏」默认是收藏目录页（普通 HTML，`<code>` 人名可点按复制；每页 10 位、全局编号、5 列 2 行数字网格、分页、搜索收藏、排序循环、返回收藏/主菜单；收藏卡新增「⬅️ 收藏目录 / 🔍 搜索收藏」行）。点「🔍 搜索收藏」（`hub:favsearch`）后发送名字、别名或昵称的一部分即可在**本地全部收藏**中查找（不请求外部站点、不写搜索历史；结果页数字按钮定位到完整收藏列表的收藏卡，分页用签名回调，可点「🌐 全网搜索」转全局搜索）；等待输入期间任意其它按钮或 `/` 命令都会退出搜索状态。收藏目录、搜索、收藏卡轮播与撤销定位都不再受 200 条截断，`/favlatest` 仍只查最近 200 位收藏的新作。
- **搜索页**：自带搜索历史入口；发送女优名即可查询，不再放磁力搜索按钮。
- **系列订阅**：不登录外部站点。`系列订阅` 页点「发现可订阅系列」从 JavDb 公开系列目录选择（每页 6 项的连续窗口，覆盖 JavDb 每页 60 项，显示作品数、已订阅状态）；订阅记录以 `javdb:` 前缀保存并按前缀分流 JavDb/JavBus 新作检查，旧 JavBus 订阅继续有效；作品详情也会显示系列名与订阅按钮。
- **设置页**：`设置` 与 `/push`、`/language`（无参数）共用同一张偏好卡，包含三种语言、三种推送模式、使用统计与帮助；导出收藏移到收藏页；当前选项为不可点击的 `disabled` 按钮并带 `success` 样式，切换后原地刷新。
- **推送与报告**：开启推送后，`每日汇总` 把收藏女优与系列订阅的新作合成一条索引（即时通知保留可复制原始磁力；汇总只给「磁力 番号」按钮与 `收藏`/`主菜单`，不再贴磁力串）；`3 日收藏报告` 每 3 天发给开启推送且有收藏的用户，统计窗口为发送日往前 3 天（含发送日），先报近 3 日新作（最多 8 部，带磁力状态与按钮），再点名其余暂无新作的收藏；没有新作时给出最近作品与说明。省略、未查到、仅统计最近 50 位都会在报告里写明；两份消息都按字段上限截断并守 4096 字符，结尾固定给出下一步。设置与帮助会说明两种推送模式和 3 日收藏报告的关系。
- **资料与收藏卡**：社媒账号直接写在正文（平台 + 可见 handle/链接），不再只作为链接按钮；资料页覆盖全部可用个人信息，收藏卡在 1024 字符上限内补充关键字段并在超限时回退文本。
- **兼容**：全部旧命令（`/search` `/magnet` `/m` 解析为引导卡）、`lang:` / `pushmode:` 回调、`nav:page:...` 导航与 `act:` 签名按钮继续可用；新增的 `hub:discover` / `hub:collection` / `hub:series` / `hub:favlatest` / `hub:stats` / `hub:exportfav` / `hub:seriesdiscover:<page>` 只负责无敏感数据的快捷入口。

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
| `RANK_FEATURE_AVATARS` | `1` | 是否在热门榜/新人榜中附带头像照片卡（默认开启） |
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
│   │   │   ├── formatters/     # 资料/作品/磁力/收藏/排行/推送 HTML 与键盘；ui.rs 提供 v3 富文本基础件（rich_title/rich_para/rich_footer/rich_details/rich_table/caption_title/rich_to_basic_html 等）
│   │   │   ├── handlers/       # 命令、回调路由与各功能处理器
│   │   │   ├── telegram/       # Telegram Bot API 客户端与类型
│   │   │   └── activity.rs / image_cache.rs / health.rs / healthcheck.rs / app.rs / migration.rs
│   │   ├── locales/            # zh_CN / en_US / ja_JP 翻译 JSON
│   │   ├── examples/           # live_probe.rs 联网探测；ui_preview.rs 三语卡片文案预览
│   │   └── tests/              # foundation 与 mock Telegram 入站 E2E 测试
│   └── javbot/                 # 可执行文件（serve/healthcheck/check-config/migrate-*/version）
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

### 界面文案预览

`crates/javbot-core/examples/ui_preview.rs` 使用真实 `zh_CN` / `en_US` / `ja_JP` 翻译和三语数据打印资料卡、即时推送卡、每日汇总、3 日收藏报告、磁力卡、收藏卡、收藏目录/搜索提示/搜索结果/空结果（合成假数据）、榜单卡、主菜单、发现、收藏、搜索提示、磁力引导、帮助、设置与启动消息（v3 输出与语义 emoji 的实际格式），便于改文案和界面结构时做快速目检：

```bash
cargo run -p javbot-core --example ui_preview
```

网页版交互预览在 [docs/ui-preview/index.html](docs/ui-preview/index.html)：打开即可从 22 个界面里选择（含每日汇总、3 日收藏报告与无新作报告），或在手机预览中点击按钮；该静态预览对应 2026-12-22 的「录像店货架」版本，v3 界面的当前形态以 [docs/ui-redesign-v3.md](docs/ui-redesign-v3.md) 与 `ui_preview` 输出为准。也可以本地起静态服务：

```bash
python3 -m http.server 8765 --bind 127.0.0.1 --directory docs/ui-preview
# 打开 http://127.0.0.1:8765/
```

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
- [DESIGN.md](DESIGN.md)：交互界面视觉系统（v3「Telegram 原生卡片」：标题先行、两种渲染模式、按钮语义、交互反馈与兼容契约）。
- [docs/ui-redesign-v3.md](docs/ui-redesign-v3.md)：对话界面 v3 的设计依据、Bot API 调研与各界面结构。
- [docs/ui-preview/index.html](docs/ui-preview/index.html)：可点击的界面改版预览（对应 2026-12-22 货架版本；v3 以 `ui-redesign-v3.md` 与 `ui_preview` 输出为准，合成演示数据）。
- [PRODUCT.md](PRODUCT.md)：产品事实、用户、约束与持久原则。
- [spec/SPEC.md](spec/SPEC.md)：rust-anything spec-first 的输入/输出/错误范围说明。
- [AGENTS.md](AGENTS.md)：仓库开发约束与兼容性不变量。
- [CONTRIBUTING.md](CONTRIBUTING.md)：贡献流程、开发命令与提交检查清单。
- [SECURITY.md](SECURITY.md)：漏洞报告渠道与部署加固建议。

## 贡献与安全

欢迎提交 Issue 与 Pull Request；提交前请阅读 [CONTRIBUTING.md](CONTRIBUTING.md) 并确保本地检查全部通过。安全漏洞请按 [SECURITY.md](SECURITY.md) 私下报告，不要在公开 Issue 中披露凭据或可利用细节。

## 许可

本项目基于 [MIT License](LICENSE) 开源。
