# 架构

## 分层

- **foundation**：`config`、`models`、`util`（番号、时区、导航、性能、HTML/文本）、`cache`、`callback`、`rate_limiter`、`navigation`。
- **data**：`db/mod.rs`（SQLite schema/连接）、`db/favorites.rs`（用户、收藏、历史、推送 outbox、待探查磁力、系列订阅、统计、设置、清理）、`db/search_cache.rs`（名字解析与资料卡二级缓存）、`migration`（旧 MySQL↔SQLite 迁移与一致性校验）。
- **services**：`services/http`（reqwest + curl/curl-impersonate 兜底、代理透传）、`name_match`、`magnet`（聚合/去重/排序/搜索）、`sources/*`（JavBus、JavDb、MissAV、Wiki、排行/新人）、`resolver`、`service::ActressService` 门面。
- **presentation**：`formatters/*` 纯 HTML/键盘渲染；`formatters/ui.rs` 提供 v3 基础件（`rich_title`/`rich_heading`/`rich_para`/`rich_footer`/`rich_quote`/`rich_details`/`rich_table`、`caption_title`、`nl2br_paras`、`rich_to_basic_html`，以及沿用 `join_blocks`/`join_meta`/`truncate_chars`）；旧的 `shelf_tag`/`card_header` 不再用于用户输出。纯文字卡片走 Rich Messages（`send_rich_message` / `edit_message_rich_text`，经 `ActivityManager::SessionForm::Rich` / `show_rich` 原地编辑，`show_rich` 失败发新删旧，发送 rich 失败用 `rich_to_basic_html` 降级为 `send_message` HTML；`handlers::common::edit_html_or_send` 富文本编辑优先、失败 `send_card`；每日汇总/3 日报告/启动提示等直接发送用 `send_card`）；照片 caption 保持普通 HTML，无图或超限回退文本会话；含可复制字段（人名/番号/磁力串/日志/查询词）的卡片走普通 HTML（`send_message` + `parse_mode: HTML` / `SessionForm::Text` / `show_text` / 照片 caption）：排行榜、磁力摘要、每日汇总、3 日收藏报告、管理健康页、资料卡、作品页/详情、收藏卡、即时推送、搜索未找到；Rich 卡片内不放 `<code>` 制造可复制假象（统计表数值直接纯文本）。语义 emoji 以 locale 文案前缀提供（三语一致，见 `DESIGN.md` 对照表），动态标题行在代码中加同类前缀（资料卡/收藏卡 `👩`、别名 `✨`、作品页/详情 `🎬`、历史按钮 `🔍 ` 不计入 14 字截断）。`telegram/types.rs` 的 `InlineKeyboardButton` 支持 `style`（`primary`/`success`/`danger`）与 `disabled`（`DisabledButton {}`，无 `callback_data`/`url`），`Message.rich_message` 用于会话恢复；`telegram` 提供 `send_chat_action`、`set_my_description`/`set_my_short_description`。`activity` 管理单活动会话（`Photo`/`Text`/`Rich` 三形态原地编辑或发新删旧，相册/附加消息挂到会话），`image_cache` 管理封面磁盘/内存 LRU。
- **interaction**：`handlers/common`（命令目录、主菜单、统一设置页、导航/`act`/`hub` 路由、鉴权、图片回退）、各功能 handler、`app`（AppState、启动、轮询、后台任务、退出清理）。
- **binary**：`crates/javbot/src/main.rs`（clap CLI、dotenv、tracing、迁移子命令）。

## 数据流

1. 长轮询 `getUpdates`，按用户串行化（取消回调绕过锁，忙碌回调返回 busy toast）。
2. `dispatch_update` 鉴权后路由命令、自由文本和回调：
   - 命令：`start/help/language/s/rank/rookie/history/stats/fav/unfav/exportfav/myfav/favlatest/series/push/admin`；`/search`、`/magnet`、`/m` 仍可解析但只返回「磁力已移到作品卡片」引导卡，不进入磁力聚合。
   - 自由文本：数字先尝试 rank 序号；含 AV 番号只回引导卡；其余走资料搜索。磁力只在 `act:magnet`（作品详情、作品列表、新作推送、每日汇总、3 日收藏报告、收藏新作逐条回退）中执行。
   - 回调：`pushmode:`、`lang:`、`cancel:`、`act:`（签名动作，含 `favfind` 收藏搜索结果分页）、`nav:`（明文导航；页名含 `favindex` 收藏目录，只用 `page`/`sort`，旧 `favlist` 收藏卡轮播保留）、`hub:`（`discover` / `collection` / `series` / `favlatest` / `stats` / `exportfav` / `seriesdiscover:<page>` / `favsearch` / `favsearchcancel`，均无敏感数据）、旧前缀（失效提示）；回调与 `/` 命令会先清除该用户的收藏搜索 pending。
3. `ActressService` 使用 L1 `TTLCache` + L2 SQLite `SearchCacheManager`；资料查询并行聚合 JavBus 最新作品、Wiki/Wikidata、JavDb 作品/头像/别名，合并去重后渲染。
4. 磁力查询并行聚合 JavBus/MissAV/Sukebei，不足时 JavDb 兜底；按 info-hash 去重、按标签权重/做种数排序，带每个来源/总预算和缓存/陈旧回退。
5. 用户活动消息由 `ActivityManager` 管理：文本/图片/富文本页原地编辑或发新删旧（富文本编辑走 `editMessageText(rich_message=…)`，`is_not_modified` 视为成功，编辑失败发新删旧，发送 rich 失败降级 `sendMessage` HTML），相册/附加交付消息挂到会话随导航删除；启动时按三语设置 `setMyDescription`/`setMyShortDescription`，长耗时网络操作前 `send_chat_action("typing")`。
6. 主菜单为 2×2 四入口（搜索女优 / 发现 / 收藏 / 设置）；发现页只放热门榜/新人榜，收藏页聚合我的收藏、收藏新作、搜索收藏、系列订阅、导出收藏，设置页整合语言、推送、统计与帮助，搜索页带搜索历史；语言/推送按钮原地刷新设置页；收藏卡对超长 caption 自动回退为文本以守住 Telegram 1024 字符限制。
7. 我的收藏默认进入收藏目录页（`nav:page:favindex:page:N:sort:X`，普通 HTML，每页 10 位、全局编号、5 列数字网格指向 `nav:page:favlist:page:<全局位置>:sort:<sort>` 收藏卡）；收藏内搜索（`hub:favsearch` → 内存 pending 180s → `on_text` 首步 `favorites::handle_fav_search_text`）只在本地完整收藏（名字/别名/昵称）匹配，不触网、不写历史；目录/搜索/`favlist`/撤销/导出不受 200 条截断，`/favlatest` 仍限最近 200 位。
8. 系列订阅使用 JavDb 公开系列目录（`/series?page=N`）作为选项；订阅 ID 以 `javdb:` 前缀存储，`ActressService::get_series_latest_ids` 按前缀分流 JavDb/JavBus，旧 JavBus 订阅继续有效。
9. 资料卡与收藏卡把社媒以「平台 + 可见 handle/链接」直接写在正文；收藏卡不再生成社媒/链接按钮行。热门榜/新人榜默认附带头像照片卡与「查看资料」按钮，新人榜解析 joyu-data 的出道日与作品数。
10. 每日汇总：outbox 汇总分支同时接受收藏与系列来源（收藏优先于系列，按 work 去重）；`format_digest` 按「收藏女优在前、系列在后」分组，输出**普通 HTML 卡片**（可复制 `<code>` 番号）：`<b>` 标题 `📬 今日新作 · N 部` + `<i>` 日期/女优数/系列数 + `01` 分组与作品行（`🎬 <code>番号</code>  📅 日期  标题`）+ `<i>` 提示，键盘为两列 `🧲 磁力 番号` 加 `⭐ 收藏`/`主菜单`；不贴原始磁力串，原始磁力只在即时通知中保留。
11. 3 日收藏报告：每小时检查、3 天全局节流、安静时段与推送门控；对最近收藏的至多 50 位查询资料，按发送日往前 3 天（含发送日）筛出近 3 日新作，按女优分组并最多列 8 部（每女优至多 2 部）；只对入列作品与无新作时的最近作品查询 JavBus 磁力数量；其余收藏以名单点名，省略/未查到/只统计 50 位均有说明，无新作用最近作品兜底；输出**普通 HTML 卡片**（可复制 `<code>` 番号），底部固定 `🆕 收藏新作`/`⭐ 我的收藏` 与 `主菜单`。

## 持久化

- SQLite 表：`users`、`favorites`、`favorite_queries`、`actress_works`、`user_push_settings`、`user_settings`、`tracking_stats`、`user_seen_works`、`push_outbox`、`push_rate_limits`、`push_outbox_sources`、`push_magnet_pending`、`user_series_subscriptions`、`name_resolutions`、`profile_cache`（与 Python 原版一致）。
- JSON 状态：`data/cache/*.json`（`sukebei/magnet_results/magnet_last_good/profile/av_meta/wiki_page/rank/javdb/missav`）、`data/callbacks.json` + `.key`、`data/covers/*.img`、`data/heartbeat`。
- 缓存写入采用临时文件 + rename；TTL 缓存 5s debounce，`durable` 强制 fsync；回调 store 30s debounce，退出时 flush。
- 回调签名密钥 32 字节随机、`0600`、硬链接 first-writer-wins，损坏时报错并保留原文件；`act:` token 签名覆盖 `prefix:key:data`，时间戳不参与签名但在 resolve 时校验 token 与存储时间两点。

## 后台任务

- 心跳每 30s 写 `data/heartbeat`；每 30s flush 回调与缓存。
- `PUSH_ENABLED=1` 时：新作检查（`PUSH_CHECK_INTERVAL`）、系列检查（逐条/汇总模式均生效）、待探查磁力（`PUSH_MAGNET_CHECK_INTERVAL`）、outbox 发送（30s）、3 日收藏报告（每小时检查，3 天节流 + 安静时段 + 仅发送给开启推送的用户；近 3 日新作 + 其余收藏 + 下一步按钮）、每日 UTC 03:00 清理（90/180 天数据 + `PRAGMA optimize` + 清理过期搜索缓存）、汇总释放（`PUSH_DIGEST_INTERVAL`）。
- 排行榜后台预热在启动时开始，定期刷新前 3 页缓存；退出时停止并 flush 状态。

## 外部数据源

- **JavBus**：直连 HTML 抓取（作品/搜索/演员/番号/磁力），限速 0.5/s；失败回落 MissAV。
- **JavDb**：HTML 抓取，2s 请求间隔、Cloudflare 冷却 5 分钟；reqwest 失败/挑战时调用系统 `curl`（浏览器 UA/头部）绕过 TLS 指纹。除演员/排行榜/作品/磁力外，还抓取公开系列目录（`/series?page=N`）与系列作品列表（`/series/{id}`），供系列订阅发现与新作检查。
- **MissAV**：搜索/详情/排行，403 按入口冷却 5 分钟；含日文新字体→中文映射。
- **Wikipedia/Wikidata**：直接 API 查询页面语言链接、简介、infobox、Wikidata claims 与社媒。
- **Sukebei**：搜索页 HTML 解析磁力，原词优先，无结果时并行变体。
- **joyu-data.com**：近期出道名单；解析姓名、头像、出道日与作品数（新人榜展示与头像卡）。
