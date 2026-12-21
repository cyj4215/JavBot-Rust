# 架构

## 分层

- **foundation**：`config`、`models`、`util`（番号、时区、导航、性能、HTML/文本）、`cache`、`callback`、`rate_limiter`、`navigation`。
- **data**：`db/mod.rs`（SQLite schema/连接）、`db/favorites.rs`（用户、收藏、历史、推送 outbox、待探查磁力、系列订阅、统计、设置、清理）、`db/search_cache.rs`（名字解析与资料卡二级缓存）。
- **services**：`services/http`（reqwest + curl 兜底）、`name_match`、`magnet`（聚合/去重/排序/搜索）、`sources/*`（JavBus、JavDb、MissAV、Wiki、排行/新人）、`resolver`、`service::ActressService` 门面。
- **presentation**：`formatters/*` 纯 HTML/键盘渲染，`telegram/*` Bot API 客户端，`activity` 单活动会话，`image_cache` 封面磁盘/内存 LRU。
- **interaction**：`handlers/common`（命令目录、菜单、导航/act 路由、鉴权、图片回退）、各功能 handler、`app`（AppState、启动、轮询、后台任务、退出清理）。
- **binary**：`crates/javbot/src/main.rs`（clap CLI、dotenv、tracing）。

## 数据流

1. 长轮询 `getUpdates`，按用户串行化（取消回调绕过锁，忙碌回调返回 busy toast）。
2. `dispatch_update` 鉴权后路由命令、自由文本和回调：
   - 命令：`start/help/language/s/rank/rookie/history/stats/search|magnet|m/fav/unfav/exportfav/myfav/favlatest/push/admin`。
   - 自由文本：数字先尝试 rank 序号；含 AV 番号走磁力；其余走资料搜索。
   - 回调：`pushmode:`、`lang:`、`cancel:`、`act:`（签名动作）、`nav:`（明文导航）、旧前缀（失效提示）。
3. `ActressService` 使用 L1 `TTLCache` + L2 SQLite `SearchCacheManager`；资料查询并行聚合 JavBus 最新作品、Wiki/Wikidata、JavDb 作品/头像/别名，合并去重后渲染。
4. 磁力查询并行聚合 JavBus/MissAV/Sukebei，不足时 JavDb 兜底；按 info-hash 去重、按标签权重/做种数排序，带每个来源/总预算和缓存/陈旧回退。
5. 用户活动消息由 `ActivityManager` 管理：文本/图片页原地编辑或发新删旧，相册/附加交付消息挂到会话随导航删除。

## 持久化

- SQLite 表：`users`、`favorites`、`favorite_queries`、`actress_works`、`user_push_settings`、`user_settings`、`tracking_stats`、`user_seen_works`、`push_outbox`、`push_rate_limits`、`push_outbox_sources`、`push_magnet_pending`、`user_series_subscriptions`、`name_resolutions`、`profile_cache`（与 Python 原版一致）。
- JSON 状态：`data/cache/*.json`（`sukebei/magnet_results/magnet_last_good/profile/av_meta/wiki_page/rank/javdb/missav`）、`data/callbacks.json` + `.key`、`data/covers/*.img`、`data/heartbeat`。
- 缓存写入采用临时文件 + rename；TTL 缓存 5s debounce，`durable` 强制 fsync；回调 store 30s debounce，退出时 flush。
- 回调签名密钥 32 字节随机、`0600`、硬链接 first-writer-wins，损坏时报错并保留原文件；`act:` token 签名覆盖 `prefix:key:data`，时间戳不参与签名但在 resolve 时校验 token 与存储时间两点。

## 后台任务

- 心跳每 30s 写 `data/heartbeat`；每 30s flush 回调与缓存。
- `PUSH_ENABLED=1` 时：新作检查（`PUSH_CHECK_INTERVAL`）、系列检查、待探查磁力（`PUSH_MAGNET_CHECK_INTERVAL`）、outbox 发送（30s）、3 日收藏报告（每小时检查，3 天节流 + 安静时段）、每日 UTC 03:00 清理（90/180 天数据 + `PRAGMA optimize` + 清理过期搜索缓存）、汇总释放（`PUSH_DIGEST_INTERVAL`）。
- 排行榜后台预热在启动时开始，定期刷新前 3 页缓存；退出时停止并 flush 状态。

## 外部数据源

- **JavBus**：直连 HTML 抓取（作品/搜索/演员/番号/磁力），限速 0.5/s；失败回落 MissAV。
- **JavDb**：HTML 抓取，2s 请求间隔、Cloudflare 冷却 5 分钟；reqwest 失败/挑战时调用系统 `curl`（浏览器 UA/头部）绕过 TLS 指纹。
- **MissAV**：搜索/详情/排行，403 按入口冷却 5 分钟；含日文新字体→中文映射。
- **Wikipedia/Wikidata**：直接 API 查询页面语言链接、简介、infobox、Wikidata claims 与社媒。
- **Sukebei**：搜索页 HTML 解析磁力，原词优先，无结果时并行变体。
- **joyu-data.com**：近期出道名单。
