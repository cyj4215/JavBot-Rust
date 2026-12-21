# 安全策略

## 支持的版本

安全修复默认应用于 `main` 分支和最新发布版本（当前为 `1.1.x`）。

## 报告漏洞

请勿通过公开 Issue 披露安全漏洞或附带任何真实凭据。请使用 GitHub 仓库的 **Security → Report a vulnerability**（Private Vulnerability Reporting）私下联系维护者，并提供：

- 受影响的版本或提交、复现步骤与影响范围；
- 必要的最小复现数据（请先脱敏 Token、Chat ID、代理凭据与个人数据）；
- 如有可能，给出修复建议。

维护者会尽快确认收到，并在修复发布前与你同步进展。

## 重点关注范围

- `TELEGRAM_BOT_TOKEN`、代理凭据、回调签名密钥等敏感信息泄露；
- 回调 token 签名、单次消费、TTL 或鉴权绕过；
- 用户白名单绕过、越权访问管理命令；
- 数据目录、缓存或上传文件路径穿越；
- 外部站点抓取中的命令注入或不安全反序列化。

## 部署加固建议

- 不要提交 `.env`、`data/`、`*.key` 或数据库文件；仓库已通过 `.gitignore` 忽略这些路径。
- 限制 `data/` 与 `.env` 的文件权限；`callbacks.json.key` 应由程序创建并保持 `0600`。
- 在个人或小范围部署时设置 `ALLOWED_USER_IDS` 与 `ADMIN_USER_ID`。
- 怀疑 `TELEGRAM_BOT_TOKEN` 泄露时，立即通过 BotFather 吊销并轮换；怀疑回调密钥泄露时，停止 Bot 后删除 `callbacks.json.key` 与旧 `callbacks.json` 再重启生成新密钥（旧按钮回调将失效）。
- 使用 Docker 时保持非 root 运行，仅挂载必要的数据卷，并按需限制出站网络访问。
