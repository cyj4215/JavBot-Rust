# Product

<!-- impeccable:product-schema 1 -->

## Platform

adaptive


Telegram Bot 原生界面：跨 Telegram iOS / Android / Desktop / Web 客户端运行的消息卡片与内联键盘，不新增 Web 应用或外部服务（用户本轮确认）。视觉工作以 Telegram 文本/HTML 与键盘能力为边界；不把它当作独立原生 App 或网页来设计。

## Users

18 岁以上的 Telegram 用户，在私聊中查询女优资料、作品与磁力，也可在群聊中查看榜单、回复序号查资料。核心用户同时做三类事：快速查询、收藏与新作追更、群聊发现与分享；三类场景同等重要（用户本轮确认）。

## Product Purpose

JavBot-Rust 是 JavBot（Python）的纯 Rust 重写：发送女优姓名即可查询资料与作品；磁力链接作为作品卡片上的动作出现，并支持收藏、排行榜/新人榜、新作推送、系列订阅、搜索历史、多语言与管理员健康检查。它把分散的外部站点查询收束为一个私人的 Telegram 助手，并保持与旧版兼容的数据、回调与交互协议。

## Positioning

一个直接嵌在聊天里的私人索引：自由文本即查询，资料、作品、磁力、收藏与推送围绕同一女优对象连续工作；同时保留旧版 SQLite schema、回调 token 与三语交互，便于无缝迁移。

## Operating Context

- 入口：Telegram 私聊中的 `/start`、`/help`、各类命令、自由文本和回调按钮；群聊中可看榜单回复序号。主菜单只保留四个模块入口：搜索女优、发现、收藏、设置。
- 会话模型：每用户只保留一个活动消息会话（`ActivityManager`），同形态原地编辑，失败则发新删旧；消息形态为 Rich 富文本、普通 HTML 文本与照片 caption 三种。
- 输入：中文/日文/英文女优名、罗马音、别名、模糊匹配；发送番号不再直接搜磁力，只返回引导卡，磁力统一从作品卡片或新作推送的「磁力 番号」按钮进入。
- 后台：新作检查、系列检查（支持 JavDb 公开系列目录订阅与旧 JavBus 订阅）、无磁力作品延迟探查、每日汇总（收藏女优与系列订阅的新作索引）、安静时段、SQLite outbox 重试、3 日收藏报告（近 3 日新作 + 其余收藏 + 下一步）、榜单缓存预热。
- 管理员：仅私聊可用 `/admin` 查看缓存、SQLite、数据源、回调存储、响应速度与最近错误。
- 语言：中文 / English / 日本語；默认跟随 Telegram 客户端语言。

## Capabilities and Constraints

本轮确认的全部兼容边界：保留全部现有命令名、回调协议、三种语言与旧消息按钮链接，只重构呈现、文案与菜单层级。

- 命令：`/start` `/help` `/language` `/s` `/rank` `/rookie` `/history` `/stats` `/fav` `/unfav` `/exportfav` `/myfav` `/favlatest` `/series` `/push` `/admin`；`/search` `/magnet` `/m` 仅保留兼容解析，返回指向作品磁力按钮的引导卡，不再作为公开搜索功能宣传。
- 功能：女优资料与作品、作品卡片内的磁力聚合、收藏轮播与导出、系列订阅（从 JavDb 公开系列目录选择）、榜单与新人榜（头像卡与新人元数据）、新作推送、每日汇总与 3 日收藏报告、历史、统计、多语言、健康检查。
- 兼容契约：SQLite 15 张表与索引、`data/` 布局、HMAC 回调 token 格式、`nav:` 明文仅用于无敏感数据导航、`favnow`/`unfavnow` 单次消费、每用户单活动会话、HTML 模板与截断规则、i18n key 集合（旧键保留，新增键只增不减）。
- Telegram 限制：分两档——Rich Messages（Bot API 10.1+：`sendRichMessage` / `editMessageText` 的 `rich_message`，正文内部上限 ≤4096 字符，可用 `h3`/`h4`/`p`/`footer`/`details`/`table` 等块级标签与 `b`/`i`/`code`/`a` 等行内标签）与普通 HTML（`b` `i` `u` `s` `code` `pre` `a` `blockquote` 等，照片 caption ≤1024 字符，超限回退文本）；按钮支持 `style`（`primary`/`success`/`danger`）与 `disabled`（Bot API 9.4 / 10.3）。无法自定义字体、颜色、间距，视觉层级由文本结构、留白、图片与键盘共同承担。
- 不改变外部抓取限速、数据源降级、推送 outbox 语义与安全约束。
- 不引入新的常驻服务、数据库表或第三方 UI 框架。

## Brand Commitments

- 产品名：JavBot。
- 现有命令名与数据来源标注（JavBus / JavDb / Wikipedia 等）必须保留。
- 18+ 成人内容场景：语气保持克制、清晰、尊重，不猎奇、不制造羞耻感；不虚构数据或来源。
- 当前无品牌视觉资产、无自定义插画或字体资源。

## Evidence on Hand

- 现有实现：`crates/javbot-core/src/formatters/`、`handlers/`、`locales/*.json`、`telegram/`。
- 产品与兼容文档：`README.md`、`docs/parity.md`、`docs/architecture.md`。
- 测试：`crates/javbot-core/tests/inbound_e2e.rs`、`tests/foundation.rs` 与 `formatters/*` 内单元测试。
- 真实内容来自外部数据源，仓库不内置第三方图片；用于设计预览的示例女优/作品/磁力数据必须是标注为合成的演示数据。
- 无现成产品截图、无品牌手册、无用户访谈证据。

## Product Principles

1. 查询优先：从任何入口都要能在最少步数内发出一次查询。
2. 三类场景同等重要：查询、收藏追更、发现/分享各有清晰入口，不互相埋没。
3. 情境优先：主菜单只放四个模块入口，具体动作由当前界面承担；用户不必在无关按钮中寻找下一步。
4. 完整但可读：全部功能都要找得到，同时每条消息只呈现当前任务需要的信息；资料与收藏卡的社媒和个人信息直接展示，不只藏在按钮后。
5. 状态诚实：加载、缓存、过期、失败、空状态与权限状态都要明确说明并给出恢复动作。
6. 兼容是产品能力：旧命令、旧按钮、三语与数据协议继续工作；兼容不阻止移除已不再开放的行为（如独立磁力搜索），旧入口给出清晰引导。
7. 周期消息先给结论：每日汇总先报日期、对象数与作品数，再列新作索引；3 日收藏报告先报近 3 日新作，再点名其余收藏并给兜底；条目有上限，省略有说明，结尾有下一步。

## Accessibility & Inclusion

- 依赖 Telegram 客户端原生可访问性：按钮必须有可读文字标签，不能只用图标或颜色传达状态。
- 适配小屏与长文本：避免超长行、重复信息；关键操作不依赖只存在于正文里的纯文本。
- 三语（CJK 与英文）文本长度差异下保持标签可用，不截断核心操作名。
- 正文与按钮文案避免纯 emoji 表达；保留已本地化的关键术语（番号、磁力、收藏、系列订阅等）；每张卡标题/标签前只用 1 个语义 emoji（三语一致，不用于导航按钮）。
