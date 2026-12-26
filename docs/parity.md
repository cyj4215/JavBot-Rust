# 迁移与验证说明

## rust-anything 使用

在父项目 JavBot（Python，独立仓库）上执行了：

- `rust-anything analyze --lang python`（及 `--whole-app`）：生成 5 个单元/依赖/风险/波次计划。
- `rust-anything rules`：读取迁移规则（原仓库暂无 `rust/RULES.md`）。
- `rust-anything new <project-dir> --name javbot`：初始化本项目的 spec-first 骨架与 `spec/`。

原项目是带大量异步、Telegram、外部站点抓取和 SQLite 状态的应用，rust-anything 的逐单元桥接/录制流程更适合纯函数校验；本项目采用等价纯 Rust 工作区实现，保留可桥接/可对比的纯函数与模型边界，并保留原 Python 项目的 SQLite、回调和缓存兼容格式。

## 与 Python 版的对应

- **保留**：环境变量与默认值（`RANK_FEATURE_AVATARS` 默认值按本轮产品决定改为开启）、既有命令解析（`/search` `/magnet` `/m` 保留解析但返回引导卡）、三语翻译（既有 i18n key 全部保留；第一轮界面收敛新增 27 个、报告内容优化新增 22 个，v3 新增 2 个，三份 locale 均 391 键，key 集合一致）、导航与签名回调 token 格式、收藏/历史/榜单/磁力/推送交互流程、SQLite 15 张表/索引、`data/` 文件布局、健康检查语义、后台任务调度语义。
- **未改变的隐藏契约**：旧 2 段回调 token 仍被拒绝；`favnow`/`unfavnow` 单次消费；明文广播仅用于 `nav:`，且 `nav:` 页面与 `src,page,sort,limit` 参数白名单未放宽；`push_outbox` 租约与 `user_seen_works` 去重；日期专用串不做时区平移；`escape_html` 覆盖所有拼入 HTML 的用户/外部数据。
- **界面重构（2026-12-22）**：
  - 采用「录像店货架」视觉语言，`formatters/ui.rs` 提供 `shelf_tag`、`card_header`、`join_meta`、`section`、`join_blocks` 基础件；卡片统一以 `〔 标签 〕` 开头，配标题、斜体说明、`01` 编号条目、留白分层与两列键盘；移除用户文案里的装饰 emoji。
  - 第一轮把主菜单扩展为 10 个入口；第二轮按用户反馈收敛为 2×2 四入口（搜索女优 / 发现 / 收藏 / 设置）：发现页只放热门榜/新人榜，收藏页聚合我的收藏、收藏新作、系列订阅、导出收藏，设置页聚合语言、推送、使用统计、帮助，搜索页自带搜索历史。
  - 独立磁力搜索退出公开界面：主菜单、帮助、启动消息、Telegram 命令菜单不再出现 `/search` 等入口；`/search`、`/magnet`、`/m` 与自由文本番号只返回引导卡；`act:magnet`/`act:copymagnet` 仅在作品详情、作品列表、新作推送等上下文保留；`run_magnet_reply` 不再写搜索历史，历史页过滤旧番号记录。
  - 系列订阅改为「公开选项 → 用户订阅 → 机器人送达」：`/series` 页点「发现可订阅系列」读取 JavDb 公开系列目录（每页 6 项的连续窗口，覆盖 JavDb 每页 60 项），订阅 ID 以 `javdb:` 前缀保存；`get_series_latest_ids` 按前缀分流 JavDb/JavBus，旧 JavBus 订阅继续有效；作品详情正文显示系列名并保留订阅按钮。
  - 收藏新作的空、失败与完成状态都带返回/重试入口；成功后在作品消息之后追加「重新查询 / 返回收藏 / 主菜单」页脚。
  - 资料卡与收藏卡把社媒直接写在正文（平台 + 可见 handle/链接），收藏卡移除社媒/链接按钮行，并补充昵称、事务所、兴趣等可得字段；完整资料仍在资料卡。
  - 热门榜默认附带头像照片卡与「查看资料」按钮；新人榜解析 joyu-data 的出道日、作品数与头像，列表展示元数据并同样发送头像卡；两个榜单键盘可互相切换。
  - 新增无敏感数据的 `hub:discover`、`hub:collection`、`hub:seriesdiscover:<page>`（原有 `hub:series` / `hub:favlatest` / `hub:stats` / `hub:exportfav` 保留）；全部旧命令、`nav:`、`act:`、`lang:`、`pushmode:` 回调与旧消息按钮继续可用，旧 `nav:page:magnet` 与旧番号历史入口降级为引导卡/过滤。
  - 旧 HTML 模板由新卡片结构替换；数据截断上限沿用既有值，并保留照片收藏卡 caption 超过 1023 字符时回退为文本的保护。
  - 每日汇总与 3 日收藏报告重排内容：每日汇总改为新作索引（`〔 每日汇总 〕` + `今日新作 · N 部` + 日期/女优数/系列数 + `01` 分组 + 每部作品一行 + 两列 `磁力 番号` + `收藏`/`主菜单`，不再贴原始磁力串；即时通知继续保留可复制原始磁力）；系列订阅新作现在也进入每日汇总，修复了 `claim_push_outbox` 汇总分支只接受收藏来源导致汇总模式下系列新作不送达的问题。
  - 3 日收藏报告改为有界速报：发送日往前 3 天（含发送日）的窗口内先报近 3 日新作（最多 8 部、每女优最多 2 部，带磁力数量或「磁力待补」），再点名其余暂无新作的收藏（最多 12 个名字）；无新作时用最近作品兜底；省略、未查到与只统计最近 50 位都有说明；只对入列作品与兜底作品查询磁力数量；底部固定 `收藏新作`/`我的收藏` 与 `主菜单`。所有字段先按上限截断再转义，单条消息守 4096 字符。旧 `report_*` 版式键保留：`report_title` 仍作报告标题，`report_latest` / `report_resource_*` / `report_no_works` 等其余旧版式键不再参与新报告渲染。
  - 设置与帮助补充说明两种推送模式与 3 日收藏报告的关系（`settings_push_hint`、`push_digest_enabled_msg`、`help_push_note`）；`push_digest_title` 改为 `今日新作 · N 部`。
- **实现差异**：
  - 使用自研轻量 Telegram Bot API 客户端（reqwest + serde），不依赖 python-telegram-bot / teloxide；支持 multipart 图片/文档上传、sendMediaGroup 相册、编辑媒体、回调应答、菜单设置。
  - 最新作品封面与 `/favlatest` 使用 `sendMediaGroup` 相册（2–10 项；单项、失败或超限时回退逐条照片 + 磁力按钮与文本），与 Python 版行为一致。
  - JavDb/MissAV/图片抓取使用 reqwest（rustls）并在需要时调用 `curl` 作为浏览器 TLS/Cloudflare 兜底；JavDb 在非 2xx、Cloudflare 挑战页或网络错误时都会触发兜底；榜单/排行缓存键、TTL、并行聚合与超时预算按原语义实现。
  - 搜索取消通过全局 pending map + `CancellationToken` 实现；`/series` 提供 JavDb 系列目录发现、订阅与取消，并支持系列新作推送；3 日收藏报告仅发送给开启推送且有收藏的用户，窗口为发送日往前 3 天（含发送日），最多检查最近收藏的 50 位，只对入列作品查询磁力数量。
  - JavDb 系列目录（`/series?page=N`）与系列详情（`/series/{id}`）复用既有 2s 串行限速、缓存与 curl 兜底；单元测试使用内联 HTML fixture，不访问网络。

## 已执行验证

### 2026-12-27：收藏目录页 + 收藏内搜索 + 移除列表 200 条截断（当前）

- **功能**：
  - 「我的收藏」默认进入**收藏目录页**（`/myfav`、`hub:collection` 的「我的收藏」按钮 → `nav:page:favindex:page:1:sort:date`；`nav:` 页名新增 `favindex`，只用已有 `page`/`sort` 键，`NAV_PARAM_KEYS` 未放宽）。普通 HTML 卡片（`show_text`，`<code>` 人名可点按复制），每页 10 位（`FAV_INDEX_PAGE_SIZE`），全局编号（第 2 页 `11..20`），5 列 2 行数字网格（按钮 `nav:page:favlist:page:<全局位置>:sort:<sort>` 直接打开旧收藏卡），分页键、`🔍 搜索收藏`（`hub:favsearch`，primary）+ `排序 · {当前排序}` 循环、`← 收藏`/`主菜单`。仅一页时副标题省略页码。
  - 收藏卡（`formatters::favorites::build_keyboard`）保留原「上一张/资料/作品/下一张」「排序+主菜单」行，新增「⬅️ 收藏目录（`((position-1)/10)+1` 页）+ 🔍 搜索收藏」行，取消收藏 danger 仍单独末行；`favquery` 的 `back_nav` 仍指 `favlist` 卡片位置。
  - 旧 `nav:page:favlist` 回调完全保留（仍为收藏卡轮播，照片/文本），不再受 200 条截断。
  - **收藏内搜索**：`hub:favsearch` 在无收藏时直接显示空收藏；否则内存 pending（`LazyLock<Mutex<HashMap<i64, PendingFavSearch>>>`，180 秒 TTL，按聊天，不落库）并 `show_rich` 提示卡（`<h3>🔍 搜索收藏</h3>` + `<p>` 含总数 + `<footer>`，仅「取消」`hub:favsearchcancel`）；`dispatch_update` 收到任何回调或 `/` 命令先清 pending（`hub:favsearch` 随后重新设置）；`on_text` 最前面先调 `favorites::handle_fav_search_text`（在数字回复/番号/全局搜索之前）。只查本地：完整 date 排序列表按 `actress_name`、`actress_data` 的 `aliases`/`nickname` 做 NFKC + 小写包含匹配，关键词 trim + 最多 80 字符，不触网、不写 `record_favorite_query`、不改统计。结果为普通 HTML（`show_text`，`<code>` 人名与 `关键词：<code>{}</code>`），数字按钮按结果局部编号但回调指向完整 date 排序列表的全局 `favlist` 位置；分页用签名 `act:favfind:<query>|<page>`（`ACT_PREFIXES` 增 `favfind`，`common::act_callback` 分支 → `favorites::fav_find_page_action`，`rsplit_once('|')`）；`🌐 全网搜索` 复用 `act:search`（生成时把 `|` 替换为空格）；操作行 `🔄 重新搜索`（primary）+ `⬅️ 收藏目录`，底行 `🌐 全网搜索` + `主菜单`。无匹配卡不显示数字网格，含 `❌ 没有找到匹配的收藏` / `💡 …` 与同样的四个按钮。
  - **数据层**：`FavoritesManager::get_all_favorites`（`get_favorites` 的 `limit <= 0` 即 SQLite `LIMIT -1`，`next_cursor` 为 `None`）返回完整列表与精确 `FavoritePage.total`；目录、搜索、`favlist` 轮播、撤销定位、`/myfav`、导出均不受 200 条截断；`/favlatest` 恢复原 200 条上限（`FAVORITES_LATEST_LIMIT`，逐位查新作的性能保护）；`db::favorites::favorite_search_meta` 读取存储快照里的别名/昵称。SQLite schema 未改。
- **交互/界面**：`hub:collection` 键盘改为 3 行：`我的收藏/收藏新作`、`搜索收藏(primary)/系列订阅`、`导出收藏/主菜单`；新增三语 12 个 key（`fav_search_title`、`fav_search_prompt`、`fav_search_prompt_hint`、`fav_search_query`、`fav_search_matches`、`fav_search_empty`、`fav_search_empty_hint`、`fav_search_again`、`fav_search_again_btn`、`fav_search_global`、`fav_index_hint`、`fav_index_btn`），`help_myfav` 三语改为「查看我的收藏目录与搜索」；三份 locale 均 **403 键**、key 集合一致（Python 校验 + `services::i18n` 必需 key 测试）。所有用户输入/外部数据先 `escape_html`（关键词以 `escape_html` 后的 `{}` 传入 locale 模板）。
- **文档**：`DESIGN.md` 新增「收藏目录与收藏内搜索」规格与 403 键说明；`AGENTS.md` 增加目录页/本地搜索/不截断/旧回调保留 invariants；`README.md` 功能表、命令表与交互说明；`docs/architecture.md` 回调/action 列表（`favindex`、`hub:favsearch`、`hub:favsearchcancel`、`act:favfind`）；`docs/ui-redesign-v3.md` 追加本次说明；`examples/ui_preview.rs` 三语新增目录页/搜索提示/搜索结果/空结果示例。
- **测试**（真实运行）：
  - `cargo fmt --all && cargo fmt --all -- --check` → 通过。
  - `cargo clippy --workspace --all-targets -- -D warnings` → 通过。
  - `cargo test --workspace` → 204 passed, 0 failed（lib 173 + foundation 13 + inbound_e2e 18 + 0 doc tests）。新增：`db::favorites` 的 `all_favorites_returns_every_row_beyond_200_with_exact_total`、`search_meta_reads_wrapped_and_flat_snapshots`；`formatters::favorites` 的目录布局/编号/回调/5 列网格/单页无分页/转义/215 条 22 页/搜索提示/本地匹配（名字·别名·昵称·大小写·NFKC）/关键词规范化/搜索结果局部编号与全局回调/分页 `favfind`/空结果/`|` 关键词全局搜索载荷；e2e 的目录页普通 HTML 与原地编辑、215+1 条 22 页与 `favlist page=216/201` 可用、搜索提示→关键词→结果→空结果→重新搜索→取消、pending 在回调/命令/空关键词/跨用户/跨聊天后的清除、旧 `favlist` 回调与取消收藏按钮；更新收藏页键盘断言与收藏卡键盘行断言。
  - `cargo run -q -p javbot-core --example ui_preview` → 三语输出目录页/搜索提示/搜索结果/空结果：目录与结果为普通 HTML（无 `<h3>/<p>/<footer>`，含 `<code>` 与数字按钮），提示为 Rich（`<h3>/<p>/<footer>`，仅「取消」）。
- **偏离/未执行**：无真实 Telegram 客户端截图；`docs/ui-preview/index.html` 静态预览未重画（以 `ui_preview` 输出为准）；`act:favfind` 分页回调由 formatter 单测与 e2e（多页结果）覆盖，未做真实网络冒烟。


### 2026-12-26 第二轮修正：可复制性回归修复 + 语义 emoji

- **触发**：v3 富文本化后界面缺少语义图标，且 Rich Messages 的 `<code>` 不能点按复制（排行榜/磁力/汇总/报告/管理页已在上一任务改回普通 HTML；本任务补齐其余界面的语义 emoji 并完成全站收尾）。
- **三语 locale（zh_CN / en_US / ja_JP 同步，均 391 键，key 集合一致，未新增/删除 key）**：
  - 主菜单/导航标题与按钮：`bot_welcome` `👋 `、`bot_started` `🚀 `、`menu_*`（搜索女优 `🔍 `、发现 `🧭 `、收藏 `⭐ `、设置 `⚙️ `、热门榜 `🏆 `、新人榜 `🌱 `、我的收藏 `⭐ `、收藏新作 `🆕 `、系列订阅 `📺 `、导出收藏 `📤 `、帮助 `📖 `、搜索历史 `🕘 `、使用统计 `📊 `、返回主菜单 `🏠 `、搜索磁力 `🧲 `）；`tag_*` 卡片标题（`tag_main` `🏠 `、`tag_search` `🔍 `、`tag_discover` `🧭 `、`tag_collection` `⭐ `、`tag_profile` `👩 `、`tag_works`/`tag_work` `🎬 `、`tag_magnets` `🧲 `、`tag_favorites` `⭐ `、`tag_favlatest` `🆕 `、`tag_history` `🕘 `、`tag_rank` `🏆 `、`tag_rookie` `🌱 `、`tag_help` `📖 `、`tag_settings` `⚙️ `、`tag_stats` `📊 `、`tag_series` `📺 `、`tag_push`/`tag_digest` `📬 `、`tag_report` `📋 `）；`nav_back`/`nav_menu`/`nav_prev`/`nav_next` 保持纯文字不动（已有大量测试引用）。
  - 设置/帮助/统计/历史：`settings_title` `⚙️ `、`settings_language` `🌐 <b>语言</b>  {}`、`settings_push` `📬 <b>新作推送</b>  {}`、`settings_hint`/`settings_push_hint` `💡 `；`help_title` `📖 `、`help_intro` `💡 `、`help_sec_query` `🔍 `、`help_sec_discover` `🧭 `、`help_favorites` `⭐ `、`help_sec_more` `📦 `、`help_commands` `📌 `；`stats_title`/`stats_empty` `📊 `、`stats_subtitle` `📈 `、`stat_*`（🔍 👩 🧲 ⭐ 🗑️）；`history_title` `🕘 `、`history_empty` 两段 `🕘 `/`💡 `、`history_total` `📊 `、`history_hint` `💡 `。
  - 搜索/资料/详细资料/作品：`search_result` `🔍 `、`search_actress` 首行前 `🔍 `、`search_loading` `⏳ `、`search_failed` `⚠️ `、`search_no_result` 改 `<b>❌ 未找到</b>  <code>{}</code>`、`search_suggestions`/`search_try_full_name` `💡 `、`search_click_button` `👇 `、`search_magnet_for` `🧲 `、`search_retry` `🔄 `；`profile_*`（👩 🆔 🔎 🎂 📏 📐 👙 🔗 📝 📚 ⭐ ✅ 🎬 ⬅️）；`ui_section_*`（📝 📌 📐 🎬 📰 ✨ 🔖 🔗 💬）；`detail_*` 字段（📋 🎂 📍 🌏 🏷️ 🩸 💼 🎭 🏢 📄 🎬 📌 🔖 📊 🎞️ 📅 🎨 🏅）；`works_*`/`work_*`（📄 🎬 🔄 👩 ⚠️ 🧲 ⏱️ ⭐ 👥 🏷️ 📺 🆔 📅 🌐 ⬅️ ⏳）。
  - 系列订阅与收藏：`series_*`（📺 💡 🧭 🔔 🔕 ✅ 🎬 ⚠️ ⏳）、`fav_*`（⭐ 🆕 ✅ 🗑️ ⚠️ ❌ 📤 🔍 🎬 👩 📌 📰 🎂 👙 🩸 🎬 📅 📊 📄 ⬅️ ➡️；`fav_page_prev` `⬅️ 上一页`、`fav_page_next` `下一页 ➡️`，旧图标 `←`/`→` 由 `⬅️`/`➡️` 取代）；`push_*`（📬 ✅ 🔕 ⚡ 📦；`push_unknown` 保持）；`rank_number_invalid` `⚠️ `；`fav_unknown_actress`/`fav_unknown_date` 保持不动。
  - 校验脚本逐 key 比对 `HEAD`：除显式改动（`search_no_result`、`settings_language`、`settings_push`、`history_empty`、`magnet_no_result`/`rank_rookie_meta` 原有键首次补前缀）外均为纯前缀追加，原有措辞与占位符不变。
- **代码层（动态文本）**：
  - `formatters/profile.rs`：资料标题行 `<b>👩 {star_name}</b>`（空名用 locale `profile_title`，不叠双 emoji）；`star_id` 保持 `<code>`（资料卡为普通 HTML/照片 caption，可复制）；`profile_id` 前加 `🆔 `；未找到分支 `search_no_result` 文案已带 `❌`。
  - `formatters/favorites.rs`：收藏卡首行 `<b>👩 {name}</b>  <i>{pos}</i>`；别名行前 `✨ `；其余标签由 locale 自动带 emoji；caption ≤1024 回退逻辑不变。
  - `handlers/works.rs`：`build_works_page` 首行 `<b>🎬 {star_name}</b>`；`build_work_detail` 首条标题（`title_cn` 或仅 `title`）前加 `🎬 ` 一次；`work_metadata` 走 locale `🆔`/`📅`。
  - `handlers/history.rs`：历史关键词按钮 `🔍 ` 前缀不计入 14 字截断（`🔍 ` + 截断后 14 字/加 `…`），卡片 footer 用 `history_hint`（`💡 `）；新增 2 个单测（真实 `AppState` + 空态）。
  - `handlers/stats.rs`：Rich 表格 `<code>{value}</code>` 改为纯文本 `{value}`（Rich `<code>` 不可点按复制），并断言渲染结果无 `<code>`。
  - `formatters/push.rs`：即时推送不再用 Rich（本就走普通 HTML caption），卡片结构改为 `<b>📬 标题</b>` / `<b>🎬 番号</b>` / `<b>👩 女优名</b>` / `<blockquote>标题</blockquote>` / `<i>📅 日期</i>`，磁力串 `<code>` 保留可复制；`push_unknown` 显示 `<b>🎬 ?</b>`。
  - `handlers/common.rs`：`menu_text`/`discover_view`/`collection_view`/`search_prompt`/`magnet_prompt`/`help_text`/`settings_view`/`startup_message_text` 继续用 locale 标题，emoji 自动来自文案，未新增硬编码。
  - `examples/ui_preview.rs`：追加三语 `MENU` / `DISCOVER` / `COLLECTION` / `SEARCH PROMPT` / `MAGNET PROMPT` / `HELP` / `SETTINGS` / `STARTUP MESSAGE` 输出。
- **全仓 `<code>` 审计**：Rich 渲染的界面均无需要复制的 `<code>`（仅帮助命令说明保留 `<code>/cmd</code>` 作展示用途；`stats` 已去 code）。可复制字段所在普通 HTML/照片 caption 保留 `<code>`：资料卡 `star_id`、作品元数据番号、收藏新作逐条文本行、搜索未找到查询词、即时推送磁力串、排行榜名单、磁力摘要、每日汇总/报告番号、管理健康页日志。
- **文档**：`DESIGN.md` 改写「无装饰 emoji」禁令 → 新增「语义 emoji 约定」对照表与「可复制性规则」，更新两种渲染模式表；`AGENTS.md` 补充三语语义 emoji 约定与「可复制字段必须走普通 HTML」，并把每日汇总/3 日报告标注为普通 HTML 卡片；`docs/architecture.md`、`README.md`、`PRODUCT.md` 同步；`docs/ui-redesign-v3.md` 文末追加「2026-12-26 调整（第二轮，现行）」。
- **实际验证**（本轮真实运行）：
  - `cargo fmt --all && cargo fmt --all -- --check` → 通过。
  - `cargo clippy --workspace --all-targets -- -D warnings` → 通过。
  - `cargo test --workspace` → **189 passed, 0 failed**（lib 162 + foundation 13 + inbound_e2e 14 + 0 doc tests）。
  - `cargo run -q -p javbot-core --example ui_preview` → 三语输出 PROFILE / PUSH / DIGEST / REPORT / REPORT QUIET / MAGNETS / FAVORITE / RANKING + MENU / DISCOVER / COLLECTION / SEARCH PROMPT / MAGNET PROMPT / HELP / SETTINGS / STARTUP MESSAGE，已目检 emoji 标题、统计无 code、历史按钮 `🔍 `、推送 `🎬 番号`/`👩 女优`。
  - 三份 locale JSON 均 391 键且 key 集合完全一致（Python 校验 + `services::i18n` 单测）。
- **兼容性未变项**：回调 token 格式与单次消费、`nav:` 白名单、`hub:` 载荷、2×2 主菜单、命令集合、三语 key 集合与数量（391）、消息 ≤4096 / caption ≤1024、外部数据先 `escape_html`、推送/汇总/报告业务逻辑与字段上限、SQLite schema；`nav_back`/`nav_menu`/`nav_prev`/`nav_next` 文案未加 emoji（保持已有测试与按钮简洁）。
- **未执行**：真实 Telegram 客户端对 emoji 的渲染截图（无真实会话环境）；`docs/ui-preview/index.html` 静态预览未按语义 emoji 重画（仍为旧版示意，以 `ui_preview` 输出为准）；真实网络下发送 Rich/普通 HTML 的上线冒烟。另外 `docs/parity.md` 上一轮 v3 记录中的「187 passed」为当时数字，本轮已完成并记录 189 passed。

### 2026-12-26 对话界面 v3（Telegram 原生卡片）后

- **调研依据**（2026-12-26 抓取 `https://core.telegram.org/bots/api` 与 `/bots/api-changelog`，当前 Bot API 10.5，2026-11-22）：9.4（2026-02-09）按钮 `style` = `primary`/`success`/`danger`；10.1（2026-06-11）Rich Messages（`sendRichMessage`、`editMessageText` 的 `rich_message`，上限 32768 字符 / 500 块 / 16 层嵌套，必须显式块标签）；10.3（2026-08-24）按钮 `disabled`（`DisabledButton {}`）；10.5 当前版本。采用 style、Rich HTML 与 disabled；未采用 `date_time` 实体、`icon_custom_emoji_id`、群聊 Ephemeral、`<tg-button>` 等。详见 `docs/ui-redesign-v3.md`。
- **改了什么**：
  - 标题先行：去掉 `〔 标签 〕` 货架标签与 `shelf_tag`/`card_header` 用户输出；文字卡片用 Rich Messages（`<h3>` 标题 + `<p>` 导语/内容 + 最多一块 `<footer>`；帮助分组与长列表用 `<details><summary>`；统计用 2 列 `<table bordered striped>`；`01` 编号条目保留），照片卡片 caption 保持普通 HTML（`<b>` 标题，≤1024 字符，超限/无图回退文本）。`formatters/ui.rs` 新增 `rich_title`/`rich_heading`/`rich_para`/`rich_footer`/`rich_quote`/`rich_details`/`rich_table`/`caption_title`/`nl2br_paras`/`rich_to_basic_html`。
  - 发送链路：`TelegramClient::send_rich_message`、`edit_message_rich_text`（请求体 `rich_message: {html, skip_entity_detection: true}`）、`send_card`（rich 失败用 `rich_to_basic_html` 降级 `sendMessage` HTML）、`send_chat_action`、`set_my_description`/`set_my_short_description`；`Message.rich_message` 用于会话恢复；`ActivityManager::SessionForm::Rich` / `show_rich`（原地编辑、`is_not_modified` 视为成功、编辑失败发新删旧、发送失败降级普通 HTML）；`handlers::common::edit_html_or_send` 富文本编辑优先。启动时按三语设置机器人短描述与描述（含默认语言回退）。
  - 按钮：`InlineKeyboardButton.style` 语义化（`primary` 每屏最多 1 个；`success` 收藏/订阅与当前激活状态；`danger` 移除类单独成行）；设置页当前语言/推送模式改为 `disabled + success`、无 `callback_data`/`url`（`InlineKeyboardButton::disabled`），去掉 `✓ ` 前缀；导航按钮默认无色。
  - 交互反馈：女优搜索、作品加载、作品详情、磁力搜索、热门榜/新人榜、收藏新作、系列发现开始前 `send_chat_action("typing")`（best-effort）；回调 answer 行为不变。
  - 文案：新增 `bot_short_description`/`bot_description`（三语同步，短描述 ≤120 / 描述 ≤512）；`bot_welcome` 改为 `<br>` 两句正文；`rank_error`/`rank_still_loading` 改为纯句；`rank_cached` 去掉 `<i>`；三份 locale 均为 **391 键**（原 389 + 2），key 集合一致，新 key 进入 `services/i18n.rs` 必需 key 测试。
- **兼容性未变项**：回调 token 格式与 `favnow`/`unfavnow` 单次消费、`nav:` 白名单（`src,page,sort,limit`）、`hub:` 快捷入口载荷、2×2 主菜单四入口、命令集合（`/search` `/magnet` `/m` 仍为引导卡）、三语 key 集合一致、消息正文 ≤4096 / caption ≤1024、外部数据先 `escape_html`、推送/每日汇总/3 日收藏报告逻辑（汇总与报告现为普通 HTML 卡片输出以保留可复制番号，业务规则与字段上限不变）、SQLite schema 与缓存布局。
- **实际验证**（本轮真实运行）：
  - `cargo fmt --all -- --check` → 通过。
  - `cargo clippy --workspace --all-targets -- -D warnings` → 通过。
  - `cargo test --workspace` → **187 passed, 0 failed**（lib 160 + foundation 13 + inbound_e2e 14 + 0 doc tests）。v3 新增覆盖：`formatters::ui` 富文本基础件/表格/`nl2br_paras`/`rich_to_basic_html` 降级（h3/h4→b，p/br→换行，footer→i，details→summary+正文，table→「单元 · 单元」行，hr 删除，基础行内标签保留）；`telegram::api` 的 `send_rich_message`/`edit_message_rich_text`/`send_card`（成功与 400 降级）/`send_chat_action`/`set_my_description`/`set_my_short_description`；`telegram::types` 的 style/disabled 序列化与 `Message.rich_message`；`activity` 的 `show_rich` 发送/原地编辑/编辑失败发新删旧/发送失败降级、`SessionForm::Rich` 恢复优先级；`app` 启动三语 bot 描述；菜单/帮助/设置/统计/历史/系列/管理页的 v3 富文本结构（无标签行、无嵌套 `<p>`、设置页 disabled+success）；`formatters::profile`/`rankings`/`push`/`report`/`magnets`/`favorites` 的标题先行与按钮语义；E2E `inbound_e2e` 覆盖 `/start` 与回调走 `sendRichMessage` / `editMessageText(rich_message=…)`、`skip_entity_detection: true`、rich 会话恢复与原地编辑、无会话回退为新 rich 消息、富文本发送失败降级 `sendMessage` HTML、设置页 disabled 按钮无 `callback_data`/`url`、`sendChatAction typing`、榜单/磁力卡片 rich 块与状态回退。
  - `cargo run -p javbot-core --example ui_preview` → 输出三语 24 张卡片（PROFILE / PUSH / DIGEST / REPORT / REPORT QUIET / MAGNETS / FAVORITE / RANKING × 3），已目检：每日汇总与 3 日报告为 `<h3>`/`<p><i>`/`<h4>`/`<footer>` Rich 结构、无 `〔 标签 〕`；资料、收藏、即时推送与榜单头像为普通 HTML caption（`<b>` 标题，≤1024 回退文本）；无原始磁力串进入汇总/报告。
- **未执行**：真实 Telegram 客户端视觉截图（无真实会话与客户端环境，未做真机渲染截图/视觉回归）；`docs/ui-preview/index.html` 静态预览未按 v3 重画（仍为上一轮「录像店货架」版式示意，页头已加说明指向 `docs/ui-redesign-v3.md` 与 `ui_preview` 输出）；真实网络下发送 Rich 消息的上线冒烟（mock 覆盖请求体与降级路径）。上线前建议在 Telegram iOS/Android/Desktop 私聊触发一次 `/start`、`/help`、`/settings`、榜单与每日汇总目检。

### 2026-12-22 报告内容优化后（记录保留）

- `cargo fmt --all -- --check` → 通过。
- `cargo clippy --workspace --all-targets -- -D warnings` → 通过。
- `cargo test --workspace` → **137 passed, 0 failed**（lib 116 + foundation 13 + inbound_e2e 8）。新增覆盖：
  - 每日汇总：`format_digest` 的收藏/系列混合分组与顺序（收藏在前、系列在后且各自稳定）、作品按日期降序与未知日期置后、`1 位女优 · 1 个系列` 摘要、系列分组 `系列 · 名称`、转义与截断（分组 30/24、番号 24、日期 16、标题 48 字符）、两列磁力按钮与 `收藏`/`主菜单` 页脚、签名 `act:magnet` 解析回番号、无原始磁力串、空列表与未知日期；DB 层 `digest_claims_series_only_outbox_rows`（系列来源可在汇总模式被认领）与 `digest_dedupes_favorite_and_series_source_for_same_work`（同一作品收藏来源优先）；E2E `digest_delivers_favorite_and_series_works_as_index_card` 验证 mock Telegram 下收藏 + 系列新作合成一条汇总消息、键盘布局、页脚回调与 `user_seen_works` 写入。
  - 3 日收藏报告：窗口 `today-3..=today`（含跨年）；近期日期仅接受区间内可解析的 `YYYY-MM-DD`（起止边界、区间外、未来、未知、空、畸形日期）；最近/安静/未查到分类；按最新作品日期降序分组、每女优最多 2 部、总共最多 8 部与省略计数；完整报告、无新作兜底（最近作品 + 其余收藏）、全部未查到单段状态、省略/未查到/仅统计 50 位的说明顺序与精确文案；转义与截断；两列磁力按钮与 `收藏新作`/`我的收藏`/`主菜单` 页脚及回调；对抗性输入下可见文本（去标签并反转义后）< 4096。磁力数量只对入列作品与兜底最近作品查询由 `fill_magnet_counts` 保证（代码审查，无真实网络断言）。
  - i18n：三份 locale 均 389 键且 key 集合一致；`tag_digest`、`tag_report`、`push_digest_hint`、`report_subtitle` 等新 key 进入必需 key 测试；帮助新增推送/报告说明行。
- `cargo build --workspace --release` → 通过。
- `cargo run -p javbot-core --example ui_preview` → 输出三语资料、即时推送、每日汇总、3 日收藏报告（有/无新作）、磁力、收藏与榜单卡片，已目检摘要、分组、作品行、磁力状态与按钮行。
- 网页交互预览（`docs/ui-preview/`，`http://127.0.0.1:8765/`）本机 Chrome 实测：22 个界面均可从侧栏到达；每日汇总含 5 个磁力按钮 + `收藏`/`主菜单`；3 日收藏报告含 3 个磁力按钮 + `收藏新作`/`我的收藏`/`主菜单`；无新作报告含 `磁力 SSIS-990` + 页脚；两屏正文均不含 `magnet:?xt=`；设置与帮助正文含 3 日报告说明；1440×1000 与 390×844 无横向溢出；控制台 0 错误。预览为合成演示数据。
- **未执行**：没有真实 Telegram Bot 会话与客户端截图环境，未对真实客户端渲染做截图/视觉回归；没有在真实网络下触发一次每日汇总或 3 日收藏报告（单测/E2E 覆盖数据收集、格式化与 mock 发送；真实 JavBus 资料/磁力查询与发送仍需上线冒烟）。上线前建议在 Telegram 私聊把推送切到「每日汇总」观察一天，并确认 3 日收藏报告实际到达。

### 2026-12-22 第二轮反馈后（记录保留）

- `cargo fmt --all -- --check` → 通过。
- `cargo clippy --workspace --all-targets -- -D warnings` → 通过。
- `cargo test --workspace` → **111 passed, 0 failed**（lib 91 + foundation 13 + inbound_e2e 7）。新增覆盖：
  - 导航：主菜单 2×2 四入口、`hub:discover` / `hub:collection` 原地刷新、搜索页历史入口、设置页统计/帮助（导出移至收藏）、`/help` 与命令目录不再出现 `/search`、`/search` `/magnet` `/m` 与自由文本番号返回引导卡且不写历史/不增磁力统计、`act:magnet` / `act:copymagnet` 前缀保留、历史过滤旧番号记录。
  - 系列订阅：JavDb 公开目录解析（名称/作品数/畸形项/Cloudflare 空页）、6 项窗口对 60 项源页的映射与末页判定、`javdb:` 前缀已订阅标记、订阅/取消的 `list` / 详情 / `discover:<page>` 载荷与原地刷新、JavDb 系列作品 ID 复用作品解析、作品详情正文系列名转义与截断、新作检查按前缀分流且旧 JavBus 订阅仍生效。
  - 收藏与资料：收藏新作页脚键盘（重新查询／返回收藏／主菜单）在成功、空、失败与无封面路径的一致性，照片收藏卡 caption <1024 回退文本，社媒内联（平台 + handle／host-path、去重 @、8 条上限、非 http(s) 不生成链接、HTML 转义），收藏卡移除社媒／链接按钮行并补充昵称/事务所/兴趣，live 与存储快照回退。
  - 榜单：`RANK_FEATURE_AVATARS` 默认开启、头像卡在命令与翻页回调两条路径发送且上限 3 张并附「查看资料」签名回调、翻页/跨榜时清理旧页附件且绝不删除主消息或外来消息、新人榜解析头像/出道日/作品数（含跨年与缺省）、新人元数据行、跨榜键盘与页码守卫、热门榜回复序号查资料保留。
  - 官网口径：三份 locale 均 367 键且 key 集合一致，新增 27 个界面 key 全部存在。
- `cargo build --workspace --release` → 通过。
- `cargo run -p javbot-core --example ui_preview` → 输出三语资料／推送／磁力／收藏／榜单卡片，已检查资料卡「社媒」段落与内联链接结构。
- 网页交互预览（`docs/ui-preview/`，静态服务 `http://127.0.0.1:8765/`）用本机 Chrome 实测：19 个界面均可从侧栏与手机按钮到达；主菜单 4 键、发现 3 键、收藏 5 键；收藏新作 3 条消息后页脚为「重新查询／← 收藏／主菜单」；热门榜 4 条消息含 3 张 `#01`–`#03` 头像卡；发现系列显示已订阅标记、4 个订阅按钮、下一页与我的订阅；点击订阅按钮出现 toast；帮助正文不含 `/search`；1440×1000 与 390×844 均无横向溢出；控制台 0 错误。预览内容为合成演示数据与占位封面。
- **未执行**：没有真实 Telegram Bot 会话与客户端截图环境，未对真实客户端渲染做截图/视觉回归；上线前需在 Telegram iOS/Android/Desktop 上目检一次。独立 QA 子智能体因模型配额中断，最终逐条核对与浏览器验收由 lead 亲自完成。

### 2026-12-22 第一轮界面重构后（记录保留）

- `cargo fmt --all -- --check` → 通过；`cargo clippy --workspace --all-targets -- -D warnings` → 通过。
- `cargo test --workspace` → 76 passed（当时基线：lib 58 + foundation 13 + inbound_e2e 5）；`cargo build --workspace --release` → 通过。
- 界面目检：`cargo run -p javbot-core --example ui_preview` 三语卡片输出已人工检查。

### 此前验证记录（2026-12-21 及以前，本轮未重跑）

- 真实 Telegram 联网验证：`getMe`、`sendMessage`、multipart `send_photo`、`send_media_group` 2 张、`javbot serve` 启动/命令菜单/排行榜预热/心跳/优雅退出。
- 真实外部数据探测（`examples/live_probe.rs`）：`三上悠亚` / `河北彩花` 查询、热门榜与新人榜、`SSIS-123` 磁力聚合；JavBus 验证页 / MissAV 403 时 Sukebei 结果仍返回。
- Docker 镜像构建、容器内 `healthcheck` 与 `docker compose` 启动 / 健康检查 / 清理。
- `rust-anything spec check` 对已批准 `version` 用例通过；fmt、clippy、test、unsafe、placeholders 全部通过。
- 旧版基线：`pytest tests/unit` → 958 passed, 1 failed（原有时间相关失败，与本项目重写无关）。

## 未执行项

- 真实 Telegram 用户账号发起的入站 update（Bot Token 无法伪造用户消息；由本地 mock Telegram API 覆盖全部入站路由与回调）；旧版真实网络验证只证明出站发送、轮询与生命周期。
- 真实 Telegram 客户端对重构后界面的视觉检查（见上）。
