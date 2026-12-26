# 对话界面 v3：Telegram 原生卡片（2026-12-26）

本轮把「录像店货架」那套以 `〔 标签 〕`、粗体标签行和长段说明为主的对话界面，改成
Telegram 客户端里更常见、更干净的「标题 → 内容 → 操作」卡片：标题先行、正文分层、
小字进 footer、按钮带语义色，长内容折叠，等待有 typing 反馈。目标不是发明新视觉，
而是让机器人看起来像 2026 年的标准 Telegram bot。

调研依据：`https://core.telegram.org/bots/api` 与 `/bots/api-changelog`（2026-12-26 抓取，
当前版本 Bot API 10.5，2026-11-22）。

## 1. 可用的新平台能力（已核对官方文档）

| 版本 | 日期 | 能力 | 本轮是否采用 |
|---|---|---|---|
| 9.4 | 2026-02-09 | `InlineKeyboardButton.style` = `primary` / `success` / `danger`；`icon_custom_emoji_id` 需机器人所有者 Premium | 采用 style；不用自定义 emoji |
| 9.5 | 2026-03-01 | `date_time` 实体（`<tg-time unix=… format=…>`） | 暂不用（时区由 `DISPLAY_TZ` 决定，保持现状） |
| 10.1 | 2026-06-11 | Rich Messages：`sendRichMessage`；`InputRichMessage{html\|markdown\|blocks}`；`editMessageText` 支持 `rich_message`；上限 32768 字符 / 500 块 / 16 层嵌套 / 50 媒体 / 20 列 | **核心采用**（html 模式） |
| 10.2 | 2026-07-14 | 群聊 Ephemeral messages、Communities | 不用（私聊机器人） |
| 10.3 | 2026-08-24 | `InlineKeyboardButton.disabled`（`DisabledButton{}`，点了无反应）；`force_reply` 键盘开关；Rich 内嵌按钮 | 采用 disabled |
| 10.4–10.5 | 2026-11 | HTML Widgets、`setMySettings`、私聊话题侧栏等 | 不用 |

Rich HTML 可用块级标签：`<h1>`–`<h6>`、`<p>`、`<footer>`、`<hr/>`、`<ul>/<ol>/<li>`、
`<blockquote>`（含 `expandable`）、`<aside>`、`<details><summary>`、`<table bordered striped>`
等；行内标签含 `<b>/<strong>`、`<i>/<em>`、`<u>`、`<s>`、`<code>`、`<mark>`、`<tg-spoiler>`、
`<a href>`、`<br>`、`<tg-time>`、`<tg-emoji>`、`<tg-button>`。富文本正文里的裸换行会被当
空白处理，**必须显式使用块标签**（`<p>`、`<br>`、列表等），不能沿用普通消息的 `\n` 分行。
`InputRichMessage` 可带 `skip_entity_detection: true` 关闭 URL/命令/话题标签的自动识别。

仍然必须保持的既有契约（AGENTS.md / docs/parity.md）：回调 token 格式、`nav:` 白名单、
`favnow`/`unfavnow` 单次消费、2×2 主菜单四入口、命令集合、三份 locale key 集合一致、
消息正文 ≤ 4096 字符、照片 caption ≤ 1024 字符、所有外部文本先
`escape_html` / `escape_html_attr`、SQLite 与缓存布局、推送/汇总/报告逻辑。

## 2. 视觉系统

### 2.1 卡片结构

1. **标题先行**：每张卡片第一块是标题，不再有 `〔 标签 〕` 货架标签。
   - 文字卡片：`<h3>标题</h3>`。
   - 照片卡片 caption：`<b>标题</b>`（caption 只支持普通 HTML，见 §2.2）。
2. **导语**：一句话说明或提示，放在 `<p>`（可含 `<i>`）。
3. **内容**：事实、条目、表格；分节时用 `<h4>` 小标题或每节独立 `<p>`。
4. **页脚**：来源、时间、页码、补充提示放 `<footer>`；每张卡最多一块 footer，且放在最后。
5. **操作**：动作全部交给 inline keyboard；正文里的 `<code>` 只用于番号、命令、磁力串。
6. 不用 `—` 分隔线块、不用装饰性括号标签（2026-12-26 第二轮起恢复克制的语义 emoji，见文末「2026-12-26 调整」）；保留现有 `01`/`02` 编号条目
   （榜单回复序号、汇总分组、历史都依赖它）。

### 2.2 两种渲染模式

| 模式 | 场景 | 允许标签 | 发送方式 |
|---|---|---|---|
| Rich HTML | 所有纯文字卡片（菜单、提示、帮助、设置、统计、历史、系列、榜单文字页、磁力列表、每日汇总、3 日报告、管理页） | §1 所列富文本标签 | `sendRichMessage` / `editMessageText(rich_message=…)` |
| 普通 HTML（caption） | 带图卡片（资料卡、作品页、作品详情、收藏卡、即时推送、榜单头像 caption）及照片失败/超长回退 | `<b> <i> <u> <s> <code> <pre> <a> <blockquote>` | `sendPhoto`/`sendMessage`/`editMessageCaption`/`editMessageText`（parse_mode HTML） |

照片卡片的文字回退（无头像、无封面、caption 超长）继续走普通 HTML 文本会话（保持
现有 newline 分行），**不要**把富文本块塞进被 photo 和 text 共用的字符串。

### 2.3 `formatters::ui` 基础件（替换 shelf_tag）

```rust
pub fn rich_title(text: &str) -> String      // "<h3>{text}</h3>"
pub fn rich_heading(text: &str) -> String    // "<h4>{text}</h4>"
pub fn rich_para(text: &str) -> String       // "<p>{text}</p>"
pub fn rich_footer(text: &str) -> String     // "<footer>{text}</footer>"
pub fn rich_quote(text: &str) -> String      // "<blockquote>{text}</blockquote>"
pub fn rich_details(summary: &str, body: &str, open: bool) -> String
pub fn rich_table(rows: &[(String, String)]) -> String   // 2 列，<table bordered striped>
pub fn caption_title(text: &str) -> String   // "<b>{text}</b>"
pub fn rich_to_basic_html(html: &str) -> String  // 降级用：h3/h4→b，p/br→换行，footer→i，
                                                  // details→summary+正文，table→“单元 · 单元”行，
                                                  // hr 删除，其余基础标签保留
```

- 这些函数不加转义；调用方延续现有做法，外部/用户数据先 `escape_html`，属性先
  `escape_html_attr`。
- `shelf_tag` 不再被任何用户输出使用；可保留为弃用函数或删除（同步测试）。
- 照片 caption 的标题用 `caption_title`；富文本卡片标题用 `rich_title`。
- 保留 `join_blocks`，但富文本调用方传的是已带块标签的字符串。

### 2.4 键盘与按钮语义

- `InlineKeyboardButton` 增加 `style: Option<String>`（`primary` / `success` / `danger`）与
  `disabled: Option<DisabledButton>`（`DisabledButton {}`，序列化为 `{}`）。省略时字段不序列化。
  `disabled` 按钮必须没有 `callback_data` / `url`（`InlineKeyboardButton::disabled(text)`）。
- 语义：
  - `primary`：本屏唯一的主行动；每屏最多 1 个。
  - `success`：正向动作（收藏、订阅、保存）或当前激活状态。
  - `danger`：不可逆/移除类动作（取消收藏、取消订阅、关闭推送、撤销删除类）；单独占一行。
  - `disabled`：仅用于「当前选中项」（设置页当前语言、当前推送模式）与不可点击状态。
  - 其余导航（返回、主菜单、翻页、排序、设置、帮助）不加颜色。
- 具体分配（无 `primary` 的屏就不加）：
  - 主菜单：`搜索女优` primary；其余默认。
  - 发现 / 收藏 / 帮助 / 设置底部导航：全部默认。
  - 磁力引导卡：`搜索女优` primary；`主菜单` 默认。
  - 设置：当前语言按钮 `disabled` + `success`；当前推送模式按钮 `disabled` + `success`；
    未选中的「关闭推送」按钮 `danger`；其余默认。文案不再带 `✓ ` 前缀。
  - 资料卡：`收藏` success；`已收藏` success（仍是取消收藏动作）；`最新作品` primary；
    `← 返回` / `主菜单` 默认。
  - 作品页：`磁力` primary；`详情` / 翻页 / `在浏览器查看` / 返回 / 主菜单默认。
  - 作品详情：`磁力 番号` primary；`查看系列`→订阅按钮 success，已订阅时取消订阅 danger；
    返回 / 主菜单默认。
  - 收藏卡：`取消收藏` danger（单独一行或末行）；其余默认（含 `撤销`）。
  - 榜单：`查看资料` 头像卡按钮默认；翻页 / 跨榜 / 主菜单默认。
  - 磁力列表复制按钮默认（已有 copy_text 按钮照旧）。
  - 系列发现：未订阅的 `订阅 · name` 默认；`已订阅` 仅在正文以 `series_subscribed_mark` 标注；
    翻页 / 我的订阅 / 主菜单默认。
  - 汇总 / 报告：`磁力 番号` 两列默认；`收藏`/`收藏新作`/`我的收藏`/`主菜单` 默认。

### 2.5 发送层

- `TelegramClient` 新增：
  - `send_rich_message(chat_id, html, reply_markup: Option<&InlineKeyboardMarkup>) -> Result<Message>`
    请求体 `{chat_id, rich_message: {html, skip_entity_detection: true}, reply_markup?}`；
  - `edit_message_rich_text(chat_id, message_id, html, reply_markup) -> Result<Message>`
    请求体 `{chat_id, message_id, rich_message: {html, skip_entity_detection: true}, reply_markup?}`；
  - `send_chat_action(chat_id, action)`（`sendChatAction`，返回 bool，失败只记 debug）；
  - `set_my_description(description, language_code)`、`set_my_short_description(...)`。
- `Message` 增加 `rich_message: Option<serde_json::Value>`（`#[serde(default)]`），用于恢复会话与测试。
- `ActivityManager`：
  - 新增 `SessionForm::Rich`。`show_rich` / `send_replace(..., SessionForm::Rich, ..., None, kb)`：
    编辑走 `edit_message_rich_text`，发送走 `send_rich_message`；`is_not_modified` 视为成功；
    编辑失败沿用「发新删旧」；发送 rich 失败时用 `rich_to_basic_html` 降级到 `send_message` 后再失败才上报。
  - `SessionForm::Text` 继续走普通 HTML（供照片卡文字回退和短文本）。
  - `restore_callback_session`：photo → Photo；`rich_message` 有值 → Rich；`text` 有值 → Text。
- `handlers::common::edit_html_or_send` 改为富文本编辑优先（`edit_message_rich_text`），
  失败时 `send_rich_message`（仅用于设置/推送等富文本页；调用点不变）。
- 直接发送纯文字贺卡的地方（每日汇总、3 日报告、启动通知可选）改用
  `send_card` 辅助函数（即 `send_rich_message` + `rich_to_basic_html` 降级）。
- 所有拼接出的富文本卡片遵守既有长度上限（消息正文 ≤4096 字符，保持现有截断/上限逻辑）。

### 2.6 交互反馈与机器人资料

- 在启动时为三语言设置 `setMyShortDescription` / `setMyDescription`（新增 locale key：
  `bot_short_description`、`bot_description`，三份语言同步；短描述 ≤120 字符、描述 ≤512 字符）。
- 长耗时网络操作开始前调用 `send_chat_action(chat_id, "typing")`（best-effort，失败忽略）：
  女优搜索、作品加载、作品详情、磁力搜索、热门榜/新人榜、收藏新作、系列发现。
- 回调 toast 行为保持；已有 `answerCallbackQuery` 文案不变。
- 设置页当前语言/推送按钮：选中项 disabled + success，未选中项保持可点。

## 3. 各界面标题与结构（文案复用现有 locale key；可改写 key 的值但不得删 key）

| 界面 | 标题（rich_title / caption_title） | 结构要点 |
|---|---|---|
| 主菜单 `/start` | `tag_main`（主菜单） | `<p>{bot_welcome}</p>`；`bot_welcome` 改为两句纯文本（见 §4） |
| 发现 `hub:discover` | `menu_discover` | `<p><i>{discover_hint}</i></p>` |
| 收藏 `hub:collection` | `menu_collection` | `<p><i>{collection_hint}</i></p>` |
| 搜索输入页 | `menu_search_actress` | `<p>{search_actress}</p>`；`<footer>{help_av_id}</footer>` |
| 磁力引导卡 | `magnet_retired_title` | `<p>{magnet_retired_body}</p>` |
| 帮助 | `help_title` | `<p><i>{help_intro}</i></p>`；每个分组 `<details><summary>{help_sec_*}</summary>`，`查询` 一组默认展开（`open`），其余收起；分组内每条命令一行 `<p>`；footer 依次 `help_push_note`、`help_free_text`、`help_av_id`（`<br>` 分隔） |
| 设置 | `settings_title` | `<p>{settings_language}<br>{settings_push}</p>`；`<p><i>{settings_push_hint}</i></p>`；`<footer>{settings_hint}</footer>`；当前选项按钮 disabled success |
| 使用统计 | `stats_title` | `<p><i>{stats_subtitle}</i></p>`；2 列 `<table bordered striped>`，每行 指标名 / 数值；无数据时 `<p>{stats_empty}</p>` |
| 搜索历史 | `history_title` | `<p><i>{history_total}</i></p>`；条目 `<p><b>01</b>  <b>名字</b>  <i>时间</i></p>`；`<footer>` 放页码与 `history_hint` |
| 系列订阅 | `series_list_title` | `<p><i>{series_count}</i></p>`；条目 `<p><b>01</b> 名字</p>`；`<p>{series_list_hint}</p>`；空态 `<p>{series_list_empty}</p>` |
| 发现系列 | `series_discover_title` | `<p><i>{series_discover_source}</i></p>`；`<p>{series_discover_hint}</p>`；条目 `<p><b>01</b> 名称<br><i>作品数 · 已订阅</i></p>`；错误/空态各一段落 |
| 榜单（文字页） | `rank_title` / `rookie_title` | 条目保留 `<b>01</b>  <code>名字</code>` + `<p><i>meta</i></p>`；`<footer>{rank_source\|rookie_source}</footer>`；`rank_number_hint` 用 `<p>` |
| 资料卡 | caption：`<b>姓名</b>`（无姓名：`profile_title`）；文字回退保持普通 HTML 同结构 | 去掉 `〔 女优档案 〕` 行；分节标题沿用现有 `<b>` 粗体；来源/查询时间在末行斜体 |
| 搜索无结果 | `search_suggestions` / `search_no_result` | 普通 HTML 卡片（与资料卡共用渲染）：首行 `search_no_result`（粗体「未找到」+ 查询词）、建议/用法文本 + 建议按钮；查询失败状态卡走 Rich `<h3>{tag_search}</h3>` + `<p>{search_failed}</p>` |
| 作品页 | caption：`<b>{star_name}</b>` + `<i>{works_page}</i>` | 标题行去掉 `〔 作品 〕`；标题/番号/发售行保留 |
| 作品详情 | caption：`<b>{av_id}</b>`（或现有标题） | 去掉 `〔 作品详情 〕`；正文事实行基本不变 |
| 收藏卡 | caption：`<b>{姓名}</b>` + `<i>{fav_position}</i>` | 去掉 `〔 收藏 〕` 与 `〔 徽章 〕`；徽章改 `<i>徽章1 · 徽章2</i>`；其余字段不变 |
| 磁力列表 | `magnet_result`（磁力搜索） | `<p><code>{番号}</code></p>`；条目保留 `01` 行；`<footer>` 来源/缓存提示 |
| 每日汇总 | `push_digest_title` | `<p><i>{日期 · 女优数 · 系列数}</i></p>`；分组 `<p><b>01</b>  <b>名称</b></p>` 与作品行；`<footer>{push_digest_hint}</footer>` |
| 3 日收藏报告 | `report_title` | `<p><i>{report_subtitle}</i></p>`；分节内容同现有结构；`<footer>` 放省略/未查到/范围说明 |
| 即时推送 | 普通 HTML：`<b>{push_title}</b>` + `<b>{姓名}</b>` + `<b><code>{番号}</code></b>` | 去掉 `〔 新作上架 〕` 标签；其余磁力/日期/说明保留 |
| 管理健康页 | `admin_title` | 可按同一规则用 `<h3>`/`<h4>`/`<p>`/`<footer>` 重排，不改字段 |

所有状态卡（加载、失败、空、过期）统一：标题 + 一句原因/状态 + 可行动按钮（重试 / 返回
/ 主菜单），不用标签行。现有 locale key 尽量复用；确需新增 key 时三语同步并在
`services/i18n.rs` 的必需 key 测试中登记。

## 4. 文案调整

- `bot_welcome`（三语）改为不含标题标记的两句正文：
  - zh_CN: `欢迎回来。女优资料、作品、磁力与收藏，都在这里。<br>发送女优名开始查询；磁力在作品卡片里。`
  - en_US: `Welcome back. Actress profiles, works, magnets and favorites are all here.<br>Send an actress name to start; magnets live on work cards.`
  - ja_JP: `おかえりなさい。女優プロフィール、作品、マグネット、お気に入りがここにあります。<br>女優名を送って検索開始。マグネットは作品カードから。`
- 新增 `bot_short_description` / `bot_description`：
  - zh_CN: `女优资料、作品与收藏的私人索引` / `发送女优名字即可查询资料与作品；在作品卡片查看磁力，点一次即可复制。收藏女优与系列订阅后，新作会按你的设置推送。`
  - en_US: `Your private index of actress profiles, works and favorites` / `Send an actress name to look up profiles and works. Open a work card to view magnets and copy links with one tap. Favorite actresses and subscribe to series to get new-work notifications.`
  - ja_JP: `女優プロフィール・作品・お気に入りのプライベート索引` / `女優名を送るとプロフィールと作品を検索できます。作品カードから磁石リンクを確認し、ワンタップでコピー。お気に入りやシリーズを登録すると、新作を設定に合わせて通知します。`
- 其余文案键保持原值即可；设置页去掉 `✓ ` 前缀由按钮 disabled 状态承担（`check` 辅助逻辑改掉）。

## 5. 验收

- `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、
  `cargo test --workspace` 全绿。
- `cargo run -p javbot-core --example ui_preview` 输出目检：每张卡片标题先行、无 `〔 标签 〕`、
  富文本卡片含 h3/footer 等块标签、照片 caption 只含普通 HTML、按钮带预期的
  style/disabled、图片回退仍走普通文本。
- E2E mock 覆盖：`/start` 与回调走 `sendRichMessage`/`editMessageText(rich_message=…)`，
  `is_not_modified` 不改发送路径，设置页 disabled 按钮不可回调（数据无 callback_data），
  富文本发送失败降级为 `sendMessage` HTML。
- 三份 locale 键集合一致；新 key 进入必需 key 测试。
- 回调 token/nav/hub 载荷、命令清单、2×2 菜单与既有业务行为不变。

## 6. 实施切分（dsh 任务）

1. **任务 1 — API 与发送层**：types/api 新增字段与方法、`Message.rich_message`、
   `rich_to_basic_html`、`ActivityManager` 的 Rich 会话、启动设置 bot 描述、新 locale key；
   不切换任何现有用户卡片；补单元/mock 测试；全量测试通过。
2. **任务 2 — 菜单/导航类页面**：主菜单、发现、收藏、搜索页、磁力引导、帮助、设置、
   统计、历史、系列订阅、系列发现、管理页改为 v3 结构；设置页 disabled 按钮；
   这些页面切到 Rich 会话/富文本发送；更新测试与 E2E。
3. **任务 3 — 内容卡片**：资料、搜索无结果、作品页/详情、收藏卡、榜单、磁力列表、
   每日汇总、3 日报告、即时推送的标题/结构/按钮语义；照片 caption 仍普通 HTML；
   加 typing chat action；更新测试与 E2E。
4. **任务 4 — 文档**：重写 DESIGN.md 设计系统；更新 AGENTS.md 界面约定、
   docs/architecture.md、docs/parity.md（记录研究与验证结果）；README/PRODUCT 如有
   UI 描述一并同步。


---

## 2026-12-26 调整（第二轮，现行）

- 恢复克制的语义 emoji：每张卡片标题 / 元信息标签 / 状态与结果行前 1 个语义 emoji，同一 emoji 三语一致；不堆叠，不用于导航按钮（返回/主菜单/翻页/排序）。对照表见 `DESIGN.md`「语义 emoji 约定」。
- 可复制性修正：Rich Messages 的 `<code>` 不支持点按复制；含人名、番号、磁力串、日志、查询词等可复制字段的卡片改用普通 HTML（`sendMessage(parse_mode: HTML)` / `SessionForm::Text` / `show_text` / caption），包括排行榜、磁力摘要、每日汇总、3 日收藏报告、管理健康页、资料卡/作品页/详情/收藏卡/即时推送/搜索未找到。统计表数值改为纯文本，不再用 `<code>`。
- 照片 caption 仍为普通 HTML；仍走 Rich 的仅为纯展示文字卡（主菜单/发现/收藏/搜索输入页/磁力引导/帮助/设置/统计/历史/系列订阅/发现/状态卡）。
- 三语 locale 仍为 391 键、key 集合一致；既有文案只加 emoji 前缀（`bot_welcome` 首句前 `👋 `、`bot_started` 前 `🚀 `、`search_no_result` 改为 `<b>❌ 未找到</b>  <code>{}</code>`、`settings_language`/`settings_push` 前缀加在 `<b>` 前、`history_empty` 两段分别 `🕘 `/`💡 `）。

---

## 2026-12-27 收藏目录页 + 收藏内搜索

- 「我的收藏」默认改为收藏目录页（`nav:page:favindex:page:N:sort:X`，普通 HTML，`<code>` 人名可点按复制），每页 10 位、全局编号、5 列 2 行数字网格、分页、`🔍 搜索收藏`（primary）/排序循环、`← 收藏`/`主菜单`；收藏卡新增「⬅️ 收藏目录 / 🔍 搜索收藏」行，取消收藏 danger 仍单独末行；旧 `nav:page:favlist` 收藏卡轮播回调保留且不再受 200 条截断。
- 收藏内搜索：`hub:favsearch` 发 Rich 提示（`<h3>🔍 搜索收藏</h3>` + `<p>` 含总数 + `<footer>💡 提示</footer>`，仅「取消」`hub:favsearchcancel`）；关键词在本地完整收藏的名字/别名/昵称中匹配（不触网、不写历史），结果为普通 HTML（`<code>` 人名与关键词、数字按钮指向全局 `favlist` 位置、签名 `act:favfind:<query>|<page>` 分页、`🔄 重新搜索` primary、`⬅️ 收藏目录`、`🌐 全网搜索`、`主菜单`）；空结果不显示数字网格。三语 locale 403 键，新增 12 个 key（见 `DESIGN.md`「收藏目录与收藏内搜索」）。
