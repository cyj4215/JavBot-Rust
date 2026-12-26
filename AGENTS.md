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
- 回调与导航格式、截断长度和 i18n key 集合属于兼容契约；HTML 模板可按 `DESIGN.md` 的界面系统重构，但必须同步测试与 `docs/parity.md`。
- 界面视觉语言为 v3「Telegram 原生卡片」（见 `DESIGN.md` / `docs/ui-redesign-v3.md`）：标题先行（文字卡 `<h3>`→`formatters::ui::rich_title`，照片 caption `<b>`→`caption_title`），三层结构「标题 → 导语/内容 → footer 小字」+ 键盘动作，保留 `01` 编号条目；`〔 标签 〕` / `formatters::ui::shelf_tag` / `card_header` 不再用于用户输出。
- **三语语义 emoji 约定**（2026-12-26 第二轮）：每张卡片标题 / 元信息标签 / 状态与结果行前只放 1 个语义 emoji（🏆 热门 / 🌱 新人 / 🧲 磁力 / 👩 女优 / 🎬 作品与出道 / 📺 系列 / ⭐ 收藏 / 📬 推送汇总 / 📋 报告 / 🕘 历史 / ⚙️ 设置 / 📖 帮助 / 📊 统计 / 🔍 搜索 / 🆔 番号 / 📅 日期 / ❌ 无结果 / ⚠️ 失败 / 💡 提示 / 🔄 重试 / ✅ 成功 / 🔕 关闭 / ⏳ 加载 等，详见 `DESIGN.md` 对照表）；同一 emoji 三语一致（zh_CN / en_US / ja_JP），已有 emoji 的 key 不重复加；不堆叠、不用于导航按钮（`nav_back` / `nav_menu` / `nav_prev` / `nav_next`、返回 / 主菜单 / 翻页 / 排序保持纯文字）。动态文本的标题行也在代码里加同类前缀（资料卡 `👩 名称`、收藏卡 `👩 名称` + 别名 `✨`、作品页 `🎬 名称`、作品详情首条标题 `🎬`、历史按钮 `🔍 ` 前缀不计入 14 字截断）。
- **可复制字段必须走普通 HTML**：Rich Messages 的 `<code>` 不支持客户端点按复制，因此含人名 / 番号 / 磁力串 / 日志 / 查询词等可复制字段的卡片走普通 HTML（`sendMessage(parse_mode: HTML)` / `SessionForm::Text` / `show_text` / 照片 caption）；Rich 卡片内不放 `<code>` 制造可复制假象（统计表数值直接纯文本；帮助命令说明里的 `<code>` 仅展示用途保留）。仍走 Rich 的纯展示卡片：主菜单、发现、收藏、搜索输入页、磁力引导、帮助、设置、统计、历史、系列订阅/发现、加载/失败/空/过期状态卡。普通 HTML 的例外（可复制字段卡片）：排行榜、磁力摘要、每日汇总、3 日收藏报告、管理健康页，以及资料卡/作品页/作品详情/收藏卡/即时推送/搜索未找到。
- 两种渲染模式：纯展示文字卡片走 Rich Messages（`send_rich_message` / `edit_message_rich_text` 或 `ActivityManager` 的 `SessionForm::Rich` / `show_rich`，经 `join_blocks([rich_title, rich_para, ...])` 生成，块级标签 `<h3>/<h4>/<p>/<footer>/<details><summary>/<table bordered striped>` 必须显式，`skip_entity_detection: true`；发送失败用 `rich_to_basic_html` 降级普通 HTML）；普通 HTML（`<b>/<i>/<code>/<a>/<blockquote>`）用于可复制字段卡片、全部照片 caption 及超限/无图回退，caption ≤1024，正文 ≤4096 字符内部上限保持；不要把富文本块塞进 photo/text 共用的字符串。
- 按钮语义：`InlineKeyboardButton.style` = `primary`（每屏最多 1 个主行动）/ `success`（正向动作或当前激活状态）/ `danger`（移除类，单独成行）；当前选中项用 `disabled`（`InlineKeyboardButton::disabled`，无 `callback_data`/`url`，设置页当前语言/推送模式 `disabled + success`）；返回、主菜单、翻页、排序等导航按钮默认无色。启动时按三语 `setMyShortDescription` / `setMyDescription`（`bot_short_description` / `bot_description`）；长耗时网络操作前 `send_chat_action("typing")`（best-effort）；回调立即 answer。
- 新加或改写提示语同步补充三种 locale（三份均为 403 键，key 集合一致；`bot_welcome` 为 `<br>` 两句正文，`rank_error`/`rank_still_loading` 为纯句，`rank_cached` 不含 `<i>`）。
- 主菜单为 2×2 四入口：搜索女优 / 发现 / 收藏 / 设置；发现页只放热门榜/新人榜，收藏页聚合我的收藏、收藏新作、搜索收藏、系列订阅、导出收藏（我的收藏 → `nav:page:favindex:page:1:sort:date`）；设置页聚合语言、推送、使用统计、帮助；搜索页自带搜索历史。快捷入口继续使用 `hub:` 回调（`discover`、`collection`、`series`、`favlatest`、`stats`、`exportfav`、`seriesdiscover:<page>`、`favsearch`、`favsearchcancel`），`nav:` 参数白名单与 `act:` token 格式不得放宽。
- **我的收藏默认是目录页**（`/myfav` 与收藏页按钮 → `nav:page:favindex:page:N:sort:<date|name|recent>`；`favindex` 只使用已有 `nav:` 键 `page`/`sort`，不新增键）：普通 HTML（`show_text`，`<code>` 人名可点按复制），每页 10 位、全局编号、5 列 2 行数字网格（按钮回调 `nav:page:favlist:page:<全局位置>:sort:<sort>` 打开对应收藏卡），分页键、`🔍 搜索收藏`（`hub:favsearch`，primary）+ 排序循环键、`← 收藏`/`主菜单`；收藏卡保留原按钮行并新增 `⬅️ 收藏目录`（按 `((position-1)/10)+1` 定位目录页）+ `🔍 搜索收藏` 行，取消收藏 danger 仍单独末行。旧 `nav:page:favlist:page:N:sort:X` 回调**完全保留**，仍是收藏卡轮播（照片卡/文本卡），只是不再受 200 条截断。
- **收藏内搜索**只查本地收藏（完整排序列表按 `actress_name` 与 `actress_data` 的 `aliases`/`nickname` 做 NFKC + 小写包含匹配，关键词 trim 后最多 80 字符）：**不请求 JavBus/JavDb、不写 `record_favorite_query` 搜索历史、不改统计、不改 SQLite schema、状态只在进程内存（`LazyLock<Mutex<HashMap<i64, PendingFavSearch>>>`，180 秒 TTL，按聊天）**。`hub:favsearch` 无收藏直接显示空收藏；有收藏则发 Rich 提示卡（`<h3>/<p>/<footer>`，只有「取消」`hub:favsearchcancel`）；等待输入期间，`dispatch_update` 收到任何回调或 `/` 命令都会先清 pending（随后 `hub:favsearch` 自己重新设置）；`on_text` 最前面先调 `favorites::handle_fav_search_text`。搜索结果/空结果为普通 HTML（`show_text`，含 `<code>` 人名与关键词），数字按钮指向完整 date 排序列表的全局 `favlist` 位置，分页用签名 `act:favfind:<query>|<page>`（`ACT_PREFIXES` 含 `favfind`，`rsplit_once('|')`），`🌐 全网搜索` 复用 `act:search`（生成时清除 `|`）；操作行为 `🔄 重新搜索`（primary）+ `⬅️ 收藏目录`，底行为 `🌐 全网搜索` + `主菜单`。
- **收藏列表不受 200 条截断**：目录、收藏内搜索、`favlist` 轮播、撤销定位、`/myfav`、导出均用 `FavoritesManager::get_all_favorites`（`LIMIT -1`）并返回精确 `total`；`/favlatest` 仍只取最近 200 条（逐位查新作的性能保护，`FAVORITES_LATEST_LIMIT`）。
- 磁力搜索不再提供独立入口：不加入主菜单、帮助、启动消息或 Telegram 命令目录；`/search`、`/magnet`、`/m` 与自由文本番号只返回引导卡，指向作品卡片/新作推送里的「磁力 番号」按钮；`act:magnet`/`act:copymagnet` 仅保留作品卡片、作品列表与新作推送等上下文。`run_magnet_reply` 不写搜索历史，历史只显示女优查询。
- 系列订阅采用「公开选项 → 用户订阅 → 机器人送达」：`系列订阅` 页提供 JavDb 公开系列目录（`hub:seriesdiscover:<page>`，每页 6 项，连续窗口遍历 JavDb 每页 60 项），订阅以 `javdb:` 前缀存入 `user_series_subscriptions`；`get_series_latest_ids` 按前缀分流 JavDb/JavBus，旧 JavBus 订阅保持有效；`series_toggle` 的 `list`/详情/`discover:<page>` 载荷保持兼容。
- 资料与收藏卡必须把社媒直接写在正文（平台 + 可见 handle/链接），不得只做成链接按钮；收藏卡不提供社媒/链接按钮行。女优资料要展示全部可用个人信息与社媒；收藏卡在 1024 字符上限内补充关键字段，超限回退文本。
- 热门榜默认发送头像照片卡（`RANK_FEATURE_AVATARS=1`，`RANK_AVATAR_LIMIT` 控制数量），照片带「查看资料」按钮；新人榜解析并展示出道日与作品数，同样支持头像卡；榜单键盘保留跨榜入口与主菜单。
- 每个界面只呈现当前任务需要的动作；主菜单不再罗列全部功能，具体动作由所在页面的上下文键盘承担。
- 所有拼入 HTML 的用户/外部数据必须先 `escape_html`；消息 ≤4096 字符，图片 caption ≤1024 字符（超长收藏卡回退为文本）。
- 推送：全局 `PUSH_ENABLED` 门控、安静时段、SQLite outbox 租约（120s）、单次/汇总模式、无磁力待探查表与 TTL 清理必须保持；发送成功才确认并写入 `user_seen_works`。
- 每日汇总是收藏女优与系列订阅的新作索引（**普通 HTML 卡片**，含可复制番号 `<code>`）：`<b>` 标题 `今日新作 · N 部` + `<i>` 日期/女优数/系列数 + `01` 分组条目（`<b>01</b>  <b>名称</b>` + 每部作品一行 `🎬 <code>番号</code>  📅 日期  标题`）+ 两列 `磁力 番号` 按钮 + `⭐ 收藏` / `主菜单` + `<i>` 提示；不贴原始磁力串（即时通知继续保留可复制磁力）。汇总 SQL 的 digest 分支必须同时允许 `favorite.id` 与 `series.id` 来源，并按 `source_rank` 让收藏来源优先于系列来源；每个女优/系列最多 3 部、每批最多 15 部；名称、标题与番号在转义前按上限截断，消息 ≤4096。
- 3 日收藏报告（`favorites_report_at`，3 天节流、安静时段、仅开启推送且有收藏的用户；**普通 HTML 卡片**，含可复制番号 `<code>`）先报近 3 日新作、再报其余收藏：统计窗口为发送日往前 3 天（含发送日）；最多检查最近收藏的 50 位，最多列 8 部新作（每女优最多 2 部），只对入列作品查询磁力数量；其余收藏名最多列 12 个；无新作时用最近作品兜底；省略、未查到与仅统计 50 位都有说明；底部固定 `收藏新作` / `我的收藏` / `主菜单`；字段截断在转义前完成，保证单条 ≤4096。旧 `report_*` 版式键保留：`report_title` 仍作报告标题，`report_latest` / `report_resource_*` / `report_no_works` 等其余旧版式键不再参与新报告渲染。
- 外部站点：JavBus 直连抓取限速 0.5/s；JavDb 2s 串行 + Cloudflare 冷却 + curl 子进程兜底；MissAV 403 冷却 5 分钟；Sukebei 变体并行搜索；Wiki 1/s。
- 不把密钥、Token、代理凭据写入日志、`Debug` 输出或 CLI JSON。

## Documentation

修改功能、配置、CLI、接口或持久化格式时同步更新 `README.md`、`docs/` 与 `.env.example`；无影响则不凑文档。
