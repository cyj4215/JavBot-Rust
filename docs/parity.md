# 迁移与验证说明

## rust-anything 使用

在父项目 JavBot（Python，独立仓库）上执行了：

- `rust-anything analyze --lang python`（及 `--whole-app`）：生成 5 个单元/依赖/风险/波次计划。
- `rust-anything rules`：读取迁移规则（原仓库暂无 `rust/RULES.md`）。
- `rust-anything new <project-dir> --name javbot`：初始化本项目的 spec-first 骨架与 `spec/`。

原项目是带大量异步、Telegram、外部站点抓取和 SQLite 状态的应用，rust-anything 的逐单元桥接/录制流程更适合纯函数校验；本项目采用等价纯 Rust 工作区实现，保留可桥接/可对比的纯函数与模型边界，并保留原 Python 项目的 SQLite、回调和缓存兼容格式。

## 与 Python 版的对应

- **保留**：环境变量与默认值、命令菜单/帮助/启动消息目录、i18n 三语翻译、导航与签名回调 token 格式、HTML 模板和截断规则、收藏/历史/榜单/磁力/推送交互流程、SQLite 15 张表/索引、`data/` 文件布局、健康检查语义、后台任务调度语义。
- **实现差异**：
  - 使用自研轻量 Telegram Bot API 客户端（reqwest + serde），不依赖 python-telegram-bot / teloxide；支持 multipart 图片/文档上传、sendMediaGroup 相册、编辑媒体、回调应答、菜单设置。
  - 最新作品封面与 `/favlatest` 使用 `sendMediaGroup` 相册（2–10 项；单项、失败或超限时回退逐条照片 + 磁力按钮与文本），与 Python 版行为一致；已用真实 Bot API 验证 `send_media_group` 2 项成功。
  - JavDb/MissAV/图片抓取使用 reqwest（rustls）并在需要时调用系统 `curl` 作为浏览器 TLS/Cloudflare 兜底，不依赖 curl_cffi 或 Python。
  - 榜单/排行的缓存键、TTL、并行聚合与超时预算按原语义实现；个别同步/异步边界以 tokio 等价任务实现。
  - 搜索取消通过全局 pending map + `CancellationToken` 实现，交互语义（token 单次校验、忙碌回调 toast、按用户串行）保持一致。
- **未改变的隐藏契约**：旧 2 段回调 token 仍被拒绝；`favnow`/`unfavnow` 单次消费；明文广播仅用于 `nav:`；`push_outbox` 租约与 `user_seen_works` 去重；日期专用串不做时区平移。

## 已执行验证

- 离线测试：`cargo test --workspace` → 58 passed, 0 failed（lib 46 + foundation 11 + inbound_e2e 1；覆盖番号/导航/时区/安静时段/TTL 缓存/签名回调/SQLite 收藏与推送 outbox/HTML 格式化器/HTML 解析器/服务纯函数/i18n，以及使用本地 mock Telegram API 的入站命令与回调全链路）。
- 入站 mock Telegram 端到端测试（`tests/inbound_e2e.rs`）：验证 `/start`、`/help`、`nav:page:settings`、`lang:ja_JP`、`pushmode:off`、签名 `copymagnet` 动作、旧回调失效提示，以及 `/myfav`、`/history`、`/stats`、`/push`、`/exportfav`、`/favlatest`、`/admin`、`/language en_US`、`/fav`、`/unfav`、`/s`、`/search` 均通过 Telegram API 正确响应并持久化语言/推送设置；测试过程中发现并修复了 i18n 语言映射查找错误（原实现按 key 查语言表，导致返回原始 key）。
- 静态检查：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings` 通过。
- 构建：`cargo build --workspace --release` 通过。
- CLI 冒烟：
  - `javbot version` → `javbot 1.1.0`，退出码 0。
  - `javbot check-config --json`：缺 Token 时返回 JSON 错误并退出 1；配置 Token 后返回脱敏配置并退出 0。
  - `javbot healthcheck`：临时 SQLite + 新鲜心跳返回 `ok` 退出 0；删除心跳返回 `heartbeat stale` 退出 1。
- 真实 Telegram 联网验证（2026-12-21，使用临时测试 Bot Token，未写入项目文件）：
  - `getMe` 成功。
  - 直接调用客户端：`send_message` 成功（message_id=396）、multipart 字节 `send_photo` 成功（message_id=397）、`send_media_group` 2 张成功（count=2）。
  - `javbot serve` 真实运行：启动消息发送成功、命令菜单设置无报错、JavDb 排行榜后台预热 page 1–3 各 20 人成功、心跳文件写入、`javbot healthcheck` 返回 `ok` 退出 0、SIGTERM 后记录“收到退出信号，正在关闭”并退出。
- 真实外部数据探测（`crates/javbot-core/examples/live_probe.rs`）：
  - `三上悠亚` / `河北彩花` 资料查询 found=true，返回 10 部最新作品、Wikipedia 链接、别名与 extra_info。
  - 热门榜 page=1 返回 5 条；新人榜返回 123 条。
  - `SSIS-123` 磁力查询返回 5 条 Sukebei 结果；该次 JavBus 返回 driver-verify 页面、MissAV 返回 Cloudflare 403，服务层记录为 failed 来源并继续返回 Sukebei 结果（真实网络环境下抓取源的预期降级）。
- Docker：
  - `docker build --progress=plain -t javbot-rust:test -t javbot-rust-javbot .` 成功，镜像约 128MB；最终修复后已重新构建。
  - 容器运行真实 Token 启动成功；`docker exec javbot-rust-test javbot healthcheck` 返回 `ok` 退出 0；日志包含启动消息与排行榜预热。测试容器随后已清理。
  - `docker compose up -d --build` 编排启动验证成功，容器状态 `Up (healthy)`，`docker compose exec -T javbot javbot healthcheck` 返回 `ok`；随后 `docker compose down -v` 清理并移除临时 `.env`。
- rust-anything spec check：用例 `version` 已批准；`rust-anything spec check` 返回 `done: true`，`fmt`、`clippy`、`cargo test`、`unsafe`、`placeholders` 全部通过（退出码 0）。
- 父项目基线：Python `pytest tests/unit` → 958 passed, 1 failed；失败为原有时间相关用例 `test_handlers_favorites.py::TestFavlistAction::test_card_carries_profile_aliases_and_social_links`（当前日期超出其 14 天“新作”窗口预期），与本次重写无关。
- 未执行项：真实 Telegram 用户账号发起的入站 update（Bot Token 无法伪造用户消息；已用本地 mock Telegram API 覆盖全部入站路由与回调，真实网络仅验证了出站发送、轮询与生命周期）。
