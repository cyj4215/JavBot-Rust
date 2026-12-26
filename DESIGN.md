---
name: JavBot
description: Telegram-native private index for actress profiles, works, magnets, favorites and new-work push.
version: 3 (2026-12-26)
colors:
  client-theme: "owned by the Telegram client bubble and keyboard chrome, not authored here"
  button-primary: "InlineKeyboardButton.style = primary (Bot API 9.4)"
  button-success: "InlineKeyboardButton.style = success"
  button-danger: "InlineKeyboardButton.style = danger"
typography:
  card-title:
    role: "first block of every card"
    rich: "<h3> — rich_title()"
    photoCaption: "<b> — caption_title()"
    fontFamily: "Telegram client sans"
    fontWeight: 700
  section-heading:
    rich: "<h4> — rich_heading()"
  body:
    rich: "<p> — rich_para()"
    photoCaption: "basic HTML text"
  footer:
    rich: "<footer> — rich_footer()"
    fontFamily: "Telegram client sans"
    weight: 400
  identifier:
    rich: "<code>"
    note: "work IDs, commands, magnet strings in plain-HTML (basic parse_mode) cards only; Rich cards must not rely on <code> for copy"
spacing:
  block: "blank line between blocks; no horizontal rules"
  meta: " · (middle dot)"
  index: "01, 02, 03 — flush left, two spaces after"
components:
  rich-card:
    tags: "h3 → p → h4/p → footer"
    keyboard: "inline keyboard below"
  photo-caption-card:
    tags: "b → i / text → footer as italic last line"
    keyboard: "inline keyboard below"
  primary-action:
    style: "primary — at most one per screen"
  success-action:
    style: "success — positive action or active state"
  danger-action:
    style: "danger — removal/irreversible, own row"
  disabled-action:
    style: "disabled: {} — current selection, no callback_data/url"
  nav-action:
    style: "default (no colour)"
  numbered-entry:
    index: "01"
  meter-table:
    rich: "<table bordered striped> — 2 columns"
---

# Design System: JavBot — Telegram 原生卡片（v3，2026-12-26）

## Overview

**本轮（v3）把对话界面从「录像店货架」的 `〔 标签 〕` 卡片头改成 Telegram 2026 年 bot 的惯用形态：标题先行、正文分层、小字进 footer、按钮带语义色、长内容折叠、等待有 typing 反馈。** 设计依据与完整调研见 [`docs/ui-redesign-v3.md`](docs/ui-redesign-v3.md)（Bot API 10.5，2026-11-22 版本）。

Telegram 客户端负责气泡、字体、颜色与键盘外观；这里定义的只是「哪张卡怎么排、用什么标签、按钮什么颜色」。旧「录像店货架」视觉语言（`〔 标签 〕` 货架标签、`shelf_tag`、`card_header`）不再用于任何用户输出。

**Key Characteristics:**
- **标题先行**：每张卡片第一块就是标题。文字卡用 `<h3>`，照片 caption 用 `<b>`。不再有 `〔 标签 〕` 货架标签。
- **三层结构**：标题 → 导语/内容 → footer 小字，动作交给 inline keyboard。
- **一屏一卡、原地编辑**：`ActivityManager` 按会话原地 `editMessageRichText` / `editMessageCaption`，失败才发新删旧。
- **克制的语义 emoji**：每个界面标题 / 元信息标签 / 状态与结果行前只放 1 个语义 emoji（同一 emoji 三语一致；不堆叠、不用于导航按钮如返回/主菜单/翻页/排序）；`01`/`02` 编号条目保留（榜单、汇总、历史、系列依赖它）。对照表见下节。
- **可复制性**：Rich Messages 的 `<code>` 不支持客户端点按复制，因此含人名、番号、磁力链接、日志等可复制字段的卡片必须用普通 HTML 消息；纯展示文字卡才用 Rich，Rich 卡片内不放 `<code>` 制造可复制假象。
- **所有外部数据先转义**：拼入 HTML 的用户/外部数据先 `escape_html`，属性先 `escape_html_attr`；helper 本身不加转义。

## 语义 emoji 约定（2026-12-26 第二轮）

恢复旧版克制的图标前缀，但只做「语义前缀」：每条 locale 值 / 卡片标题行最多 1 个 emoji；同一 emoji 在 zh_CN / en_US / ja_JP 三语一致；已有 emoji 的 key 不重复加；不用于导航类按钮（`nav_back` / `nav_menu` / `nav_prev` / `nav_next`、`返回` / `主菜单` / 翻页 / 排序等保持纯文字）；不堆叠多个图标。

| 语义 | emoji | 典型位置 |
|---|---|---|
| 热门/榜单 | 🏆 | `menu_rank`、`rank_title`、榜单标题 |
| 新人 | 🌱 | `menu_rookie`、`rookie_title` |
| 磁力 | 🧲 | `menu_magnet`、`tag_magnets`、`work_magnet_btn`、`search_magnet_for`、磁力搜索 |
| 女优 / 资料 | 👩 | 资料卡标题行、`tag_profile`、`fav_card_profile`、`stat_profiles_viewed` |
| 作品 / 出道 | 🎬 | `tag_works`、`tag_work`、`detail_debut`、`fav_card_works`、作品页标题行 |
| 系列 | 📺 | `menu_series`、`tag_series`、`series_*`、`work_series` |
| 收藏 | ⭐ | `menu_favorites`、`tag_favorites`、`fav_list_title`、`profile_favorite` |
| 推送 / 汇总 | 📬 | `tag_push`、`tag_digest`、`push_status`、`push_title`、`push_digest_title` |
| 报告 | 📋 | `tag_report`、`report_title`、`detail_title` |
| 历史 | 🕘 | `menu_history`、`tag_history`、`history_title` |
| 设置 | ⚙️ | `menu_settings`、`tag_settings`、`settings_title` |
| 帮助 | 📖 | `menu_help`、`tag_help`、`help_title` |
| 统计 | 📊 | `menu_stats`、`tag_stats`、`stats_title`、`stat_*`、`history_total` |
| 搜索 | 🔍 | `menu_search_actress`、`search_*`、`push_query_btn` |
| 番号 | 🆔 | `profile_id`、`work_code`、`magnet_av_id_label` |
| 日期 | 📅 | `detail_active_years`、`work_released`、`fav_seg_active`、推送日期 |
| 无结果 | ❌ | `search_no_result`、`fav_found`、`fav_no_valid` |
| 失败 / 警告 | ⚠️ | `search_failed`、`works_empty_failed`、`series_discover_error`、`*_fail*` |
| 提示 | 💡 | `settings_hint`、`history_hint`、`search_suggestions`、`help_intro` |
| 重试 | 🔄 | `search_retry`、`works_retry`、`fav_latest_refresh` |
| 成功 / 已开启 | ✅ | `profile_favorited`、`series_subscribed`、`push_enabled_msg` |
| 关闭 / 取消订阅 | 🔕 | `series_unsubscribe`、`push_mode_off_btn`、`push_status_off` |
| 请求中 | ⏳ | `search_loading`、`rank_loading`、`work_loading` |
| 订阅 / 发现 | 🔔 / 🧭 | `series_subscribe` / `menu_discover`、`series_discover_btn` |
| 其余 | 📝 📌 📐 📏 👙 🩸 🎂 📍 🌏 🏷️ 💼 🎭 🏢 📄 🎞️ 🎨 🏅 📰 🔖 🔗 💬 🗑️ 📤 🏠 🚀 👋 📈 👥 🔔 📎 | 按 key 语义（见 locale） |

## 可复制性规则

- **Rich Messages 的 `<code>` 不支持客户端点按复制**（`sendRichMessage` / `edit_message_rich_text` / `SessionForm::Rich` / `show_rich`）。用户要复制的字段（女优名、番号、磁力串、查询词、日志行）必须走普通 HTML：`sendMessage` + `parse_mode: HTML`（`TelegramClient::send_message` / `ActivityManager::show_text` / `SessionForm::Text` / `show_text`）或照片 caption（`sendPhoto` / `editMessageCaption`）。
- 纯展示文字卡（主菜单、发现、收藏、搜索提示、磁力引导、帮助、设置、统计、历史、系列订阅/发现、加载/失败/空/过期状态卡）才用 Rich Messages。
- Rich 卡片内**不要放 `<code>`** 制造可复制假象：统计表中的数值直接输出为纯文本（如 `<td>3</td>`）；命令/按钮说明里的 code 只在帮助文字中作展示用途保留。
- 可复制字段的普通 HTML 卡片保留 `<code>`：收藏目录与收藏内搜索结果页（人名、关键词）、排行榜名单、磁力摘要、每日汇总作品行、3 日报告作品行、管理健康页日志行、即时推送的磁力串、资料卡 `star_id`、作品元数据番号、收藏新作文本行、搜索「未找到」查询词。

## 两种渲染模式

| 模式 | 用于 | 允许标签 | 发送方式 | 上限 |
|---|---|---|---|---|
| **Rich HTML（纯展示）** | 纯文字卡片：主菜单、发现、收藏、搜索输入页、磁力引导、帮助、设置、统计、历史、系列订阅/发现、加载/失败/空/过期状态卡 | 必须显式块标签：`<h3>/<h4>/<p>/<footer>/<blockquote>/<details><summary>/<table bordered striped>/<ul>/<ol>`，行内 `<b>/<i>/<a>/<br>` 等（**不放 `<code>` 供复制**） | `sendRichMessage`；编辑走 `editMessageText` + `rich_message`（`skip_entity_detection: true`） | 正文 ≤4096 字符（保持内部上限逻辑） |
| **普通 HTML（可复制字段与照片 caption）** | 含可复制字段的卡片：排行榜文字页与头像 caption、磁力摘要、每日汇总、3 日收藏报告、管理健康页、资料卡、作品页、作品详情、收藏卡、即时推送、搜索未找到/建议、收藏新作文本行；以及照片失败 / caption 超长时的文本回退 | `<b> <i> <u> <s> <code> <pre> <a> <blockquote>` | `sendMessage(parse_mode: HTML)` / `sendPhoto` / `editMessageCaption` | ≤4096（文本）/ ≤1024 字符（caption，超限回退文本） |

富文本里**裸换行会被当空白处理**，所以块与块之间必须用块标签，行内换行用 `<br>`/`<p>`；不要把富文本块塞进被 photo 和 text 共用的字符串。发送失败时 `send_card` / `ActivityManager` 用 `rich_to_basic_html` 把富文本降级为普通 HTML 再 `sendMessage`（不丢消息）。

## 卡片结构

1. **标题**：`rich_title(text)` → `<h3>`；照片 caption 用 `caption_title(text)` → `<b>`。
2. **导语**：一句说明或提示，`rich_para(&format!("<i>{hint}</i>"))`。
3. **内容**：事实、条目、表格；分节用 `rich_heading` → `<h4>` 或每节独立 `<p>`。
4. **footer**：来源、时间、页码、补充提示放 `rich_footer`（`<footer>`）；每卡最多一块，放最后。
5. **动作键盘**：动作全部放 inline keyboard；正文 `<code>` 只用于普通 HTML 卡片里的可复制字段（番号、磁力串、日志、查询词）；Rich 卡片不放 `<code>`。
6. **长内容折叠**：帮助命令分组用 `rich_details(summary, body, open)`；查询组（`query`）默认展开，其余收起。
7. **统计**：`rich_table(&[(名称, 数值), ...])` 渲染 `<table bordered striped>` 两列。
8. **编号条目**：保留 `01`/`02` 索引（`<b>01</b>  <b>名称</b>`），不要改成项目符号。
9. **状态卡**（加载、失败、空、过期）：`<h3>` 标题 + 一句原因/状态 + 可行动按钮（重试 / 返回 / 主菜单），不用标签行。

## 收藏目录与收藏内搜索（2026-12-27）

「我的收藏」不再直接进入单张收藏卡轮播，而是**普通 HTML 目录页**（`nav:page:favindex:page:N:sort:X`，`/myfav` 命令与收藏页的「我的收藏」按钮都指向它；`favindex` 只用已有 `page`/`sort` 两个 nav 键）。旧 `nav:page:favlist:page:N:sort:X` 回调**完全保留**，仍是收藏卡轮播（照片卡/文本卡），其页码与目录编号共用同一份完整排序列表的全局位置。

- **目录页**：普通 HTML（`show_text` / `SessionForm::Text`，含可复制 `<code>` 人名），每页 10 位（`FAV_INDEX_PAGE_SIZE = 10`），编号为全局位置（第 2 页 `11`..`20`，依此类推），按 `sort`（`date`/`name`/`recent`，非法值回退 `date`）排序后与打开收藏卡时的位置一致。
  ```
  <b>⭐ 我的收藏</b>
  <i>📊 共 128 位 · 📄 第 1/13 页</i>

  <b>01</b>  <code>三上悠亚</code>

  ...

  <i>💡 点按下方数字打开收藏卡</i>
  ```
  仅一页时副标题省略页码（`<i>📊 共 N 位</i>`）；条目之间留空行。页脚使用 `fav_index_hint`。越界页夹到 `1..total_pages`；空收藏走现有 `fav_empty` + 空收藏键盘。
- **目录键盘**：5 列数字网格、最多 2 行（`01`..`10`，末页按实际条目裁剪），按钮标签就是编号，回调 `nav:page:favlist:page:<全局位置>:sort:<sort>`（直接复用旧收藏卡轮播，不做数字回复选择、不改 `ActivitySession` 的 rank 选择）；`total_pages > 1` 时分页行 `⬅️ 上一页` / `下一页 ➡️`（`nav:page:favindex:page:N:sort:<sort>`）；操作行 `🔍 搜索收藏`（`hub:favsearch`，**primary**）+ `排序 · {当前排序}`（切到下一个 sort 的第 1 页，导航无色）；底行 `← 收藏`（`hub:collection`）+ `主菜单`。
- **收藏卡**：在原有「上一张/资料/作品/下一张」、「排序+主菜单」行之后新增一行 `⬅️ 收藏目录`（`fav_index_btn`，`nav:page:favindex:page:((position-1)/10)+1:sort:<sort>`）+ `🔍 搜索收藏`（`hub:favsearch`），取消收藏（danger）仍单独最后一行。`资料` 仍走 `favquery`，`back_nav` 仍指向 `favlist` 卡片位置。
- **搜索提示**（`hub:favsearch`）：无收藏时直接显示现有空收藏；否则设置每用户内存 pending（180 秒 TTL，按聊天，进程内不落库）并原地替换为 **Rich** 提示卡：`<h3>🔍 搜索收藏</h3>` + `<p>`（含真实总数）+ `<footer>💡 输入后直接发送；点按「取消」退出</footer>`，键盘只有 `取消`（`hub:favsearchcancel`，清除 pending 并回到目录第 1 页 `date`）。
- **搜索输入**：等待期间的文本由 `handlers::search::on_text` 最前面的 `favorites::handle_fav_search_text` 消费（在数字回复/番号/全局搜索之前）。**只查本地收藏**（完整排序列表 + `actress_name` / `actress_data` 里的 `aliases` 与 `nickname`，NFKC + 小写包含匹配，关键词 trim 后最多 80 字符），不触网、不写 `record_favorite_query` 搜索历史、不改统计；任何其它回调和 `/` 命令都会清除 pending。
- **搜索结果**（普通 HTML，`show_text`，无 `<h3>/<p>/<footer>`，含 `<code>` 人名）：`<b>🔍 搜索收藏</b>` + `关键词：<code>{}</code>`（关键词先 `escape_html`）+ `<i>📊 匹配 N 位 · 📄 第 p/T 页</i>`（单页只显示 `📊 共 N 位`）+ 编号条目（结果局部编号 01.. 跨页递增）+ `<i>💡 点按下方数字打开收藏卡</i>`。数字按钮仍 5 列 2 行，但回调指向该条在**完整 date 排序列表**中的全局位置 `nav:page:favlist:page:<全局位置>:sort:date`；分页行用签名回调 `act:favfind:<query>|<page>`（`ACT_PREFIXES` 含 `favfind`，`rsplit_once('|')` 解析，可重用）；操作行 `🔄 重新搜索`（`hub:favsearch`，primary）+ `⬅️ 收藏目录`（`nav:page:favindex:page:1:sort:date`）；底行 `🌐 全网搜索`（现有 `act:search:<query>`，生成时把 `|` 替换为空格以免 `search_action` 截断）+ `主菜单`。
- **无匹配**：同一张普通 HTML 卡只显示标题、关键词、`<i>❌ 没有找到匹配的收藏</i>`、`<i>💡 换个名字或别名再试，也可以直接全网搜索</i>`，不显示数字网格；键盘为 `🔄 重新搜索`（primary）+ `⬅️ 收藏目录`，`🌐 全网搜索` + `主菜单`。
- **数据层**：`FavoritesManager::get_all_favorites`（`LIMIT -1`）返回完整列表与精确 `total`；目录、搜索、`favlist` 轮播、撤销定位、`/myfav` 都不受 200 条截断；`/favlatest` 仍只取最近 200 条（逐位查新作的性能保护），导出不限条数。SQLite schema 不变。
- 新 locale key（三语同步，现 403 键）：`fav_search_title`、`fav_search_prompt`、`fav_search_prompt_hint`、`fav_search_query`、`fav_search_matches`、`fav_search_empty`、`fav_search_empty_hint`、`fav_search_again`、`fav_search_again_btn`、`fav_search_global`、`fav_index_hint`、`fav_index_btn`；`help_myfav` 三语改为「查看我的收藏目录与搜索」。

## 按钮语义

`InlineKeyboardButton` 支持 `style: Option<String>`（`primary` / `success` / `danger`）与 `disabled: Option<DisabledButton>`（序列化为 `{}`），省略时不序列化；`disabled` 按钮没有 `callback_data` / `url`（`InlineKeyboardButton::disabled(text)`）。

- **primary**：本屏唯一的主行动，每屏最多 1 个（主菜单 `搜索女优`、磁力引导 `搜索女优`、资料卡 `最新作品`、作品页 `磁力`、作品详情 `磁力 番号`）。
- **success**：正向动作（收藏、订阅）或当前激活状态（设置页当前语言/推送模式用 `disabled + success`）。
- **danger**：移除/不可逆动作（收藏卡 `取消收藏`、设置页未选中的 `关闭推送`、已订阅的取消订阅）；单独成行（收藏卡单独末行）。
- **disabled**：仅用于「当前选中项」与不可点击状态；不带 `callback_data`/`url`。
- **导航**：返回、主菜单、翻页、排序、设置、帮助、跨榜等默认不加颜色。
- 键盘仍是两列网格为主，`←`/`→` 表示翻页，返回/主菜单同行；主菜单固定 2×2：搜索女优（primary）/ 发现 / 收藏 / 设置。

## 交互反馈

- 回调立即 `answerCallbackQuery`（既有 toast 文案不变）。
- 长耗时网络操作开始前 `send_chat_action(chat_id, "typing")`（best-effort，失败仅 debug）：女优搜索、作品加载、作品详情、磁力搜索、热门榜/新人榜、收藏新作、系列发现。
- 启动时按三语设置 `setMyShortDescription` / `setMyDescription`（`bot_short_description` ≤120、`bot_description` ≤512，并设置默认语言回退值）。
- 语言/推送切换原地刷新设置页；旧 `✓ ` 前缀已删除，由 `disabled + success` 承担。

## `formatters::ui` helper（v3）

```rust
pub fn rich_title(text: &str) -> String               // "<h3>{text}</h3>"
pub fn rich_heading(text: &str) -> String             // "<h4>{text}</h4>"
pub fn rich_para(text: &str) -> String                // "<p>{text}</p>"
pub fn rich_footer(text: &str) -> String              // "<footer>{text}</footer>"
pub fn rich_quote(text: &str) -> String               // "<blockquote>{text}</blockquote>"
pub fn rich_details(summary: &str, body: &str, open: bool) -> String
pub fn rich_table(rows: &[(String, String)]) -> String // 2 列 <table bordered striped>
pub fn caption_title(text: &str) -> String            // "<b>{text}</b>"
pub fn nl2br_paras(text: &str) -> String               // 空行→<p>，单换行→<br>，保留行内标签
pub fn rich_to_basic_html(html: &str) -> String        // 降级：h3/h4→b，p/br→换行，footer→i，
                                                       // details→summary+正文，table→“单元 · 单元”行，
                                                       // hr 删除，基础行内标签保留
```

- 这些函数**不加转义**；调用方延续 `escape_html` 先在、helper 在后的顺序。
- `shelf_tag` / `card_header` 仍保留在 `formatters/ui.rs` 中但**已不再用于任何用户输出**（标注弃用，任务 4 不强制删除）；新代码不要调用。
- 保留 `join_blocks`（块之间空行连接）、`join_meta`（` · ` 连接元数据）、`truncate_chars`（字符边界截断）。

## 兼容契约提示

以下契约不因视觉改写而变化，改动界面后必须保持并跑对应测试：

- 回调 token 格式（`prefix:8hexkey:16hex HMAC:unix_ts`）与 `favnow`/`unfavnow` 单次消费；
- `nav:` 明文白名单（`src,page,sort,limit`）与 `hub:` 无敏感数据快捷入口；
- 2×2 主菜单四入口与命令集合（`/search` `/magnet` `/m` 仍解析为引导卡）；
- 三份 locale key 集合一致（当前 403 键，新增收藏目录/收藏内搜索的 12 个 key 与 `bot_short_description`/`bot_description`），文案变更只改值不删 key；
- 推送 / 每日汇总 / 3 日收藏报告的逻辑与字段上限不变；
- 消息正文 ≤4096、照片 caption ≤1024，超限收藏卡回退文本；
- 所有外部数据先 `escape_html` / `escape_html_attr`。

## Do's and Don'ts

### Do
- **Do** 每张文字卡第一块用 `rich_title`（`<h3>`）起标题；照片 caption 第一行用 `caption_title`（`<b>`）。
- **Do** 导语/提示用 `<i>`，来源/时间/页码放 footer，指标用 2 列表格，帮助分组用 `<details>`。
- **Do** 保留 `01`/`02` 编号条目与 ` · ` 元数据分隔；同一张卡最多一块 footer。
- **Do** 每屏最多一个 `primary`；正向动作 `success`；移除类 `danger` 单独成行；当前选中项 `disabled + success`；导航默认无色。
- **Do** 长耗时网络操作前 `send_chat_action("typing")`，回调立即 answer。
- **Do** 复用现有 locale key（三语均 403 键，key 集合一致）；新提示同步补三种语言并进 `services/i18n.rs` 的必需 key 测试。
- **Do** 拼入 HTML 的用户/外部数据先转义；富文本块别嵌套（`rich_views_never_nest_paragraph_blocks_in_any_locale` 会抓）。
- **Do** 照片卡片文字回退走普通 HTML 文本会话，不要把 rich 块塞进共用字符串。
- **Do** 每张卡片标题 / 元信息标签 / 状态行前放 1 个语义 emoji（对照表见上）；三语同一 emoji，不堆叠，不用在导航按钮（返回/主菜单/翻页/排序）。
- **Do** 含可复制字段（人名、番号、磁力串、日志、查询词）的卡片走普通 HTML；Rich 卡片内不放 `<code>` 制造复制假象（统计表数值直接纯文本）。
- **Do** 保留主菜单 2×2、磁力入口在作品卡片/推送、社媒直接写在资料与收藏卡正文、榜单头像卡、推送/汇总/报告逻辑、旧 `nav:page:favlist` 收藏卡回调与收藏目录/收藏内搜索（只查本地、不触网）。

### Don't
- **Don't** 再用 `〔 标签 〕` / `shelf_tag` / `card_header` 作为卡片头；标题就是标题。
- **Don't** 在 Rich Messages 卡片里放 `<code>` 用于可复制数据；可复制字段必须走普通 HTML `sendMessage` / `SessionForm::Text` / caption。
- **Don't** 给导航按钮（返回、主菜单、翻页、排序）加 emoji 前缀；emoji 只作标题与元信息的语义前缀。
- **Don't** 三语使用不同 emoji，或同一 key 重复堆叠 emoji。
- **Don't** 在富文本里用裸 `\n` 分行或塞进 `<h3>`/`<p>` 之外的裸文本块。
- **Don't** 给画面加自定义字体、颜色或 CSS 效果；按钮颜色只用 `style` 的三个合法值与 `disabled`。
- **Don't** 每行按钮都上色，或让 danger 按钮和别的按钮挤在同一行。
- **Don't** 在照片 caption 里写 `<h3>`/`<p>`/`<footer>`/`<table>` 等富文本块标签；caption 只支持普通 HTML。
- **Don't** 让列表/帮助/报告在状态不明时死路一条：给重试、返回或主菜单。
- **Don't** 在每日汇总/3 日报告里贴原始磁力串；用 `磁力 番号` 按钮，原始磁力留给即时通知。
- **Don't** 把社媒和个人事实只藏进链接按钮；写进正文。
- **Don't** 在菜单/帮助/命令目录里重新宣传独立磁力搜索。
- **Don't** 改回调 token/nav/hub 载荷、命令集合、2×2 主菜单或推送/汇总/报告语义。

## 参考

- [`docs/ui-redesign-v3.md`](docs/ui-redesign-v3.md)：设计依据、Bot API 9.4/10.1/10.3/10.5 调研结论、各界面标题与结构、验收项、任务切分。
- Telegram Bot API：`https://core.telegram.org/bots/api`、`/bots/api-changelog`（2026-12-26 抓取，当前 10.5，2026-11-22）。
- [`docs/parity.md`](docs/parity.md)：v3 改动后的验证记录与兼容性未变项。
