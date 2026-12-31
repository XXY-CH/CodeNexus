# CodeNexus AI 服务

远程模式下，Web 完成身份与资源授权、赛中限制、按账户扣额、业务结果校验和降级。独立进程 `codenexus-ai` 持有模型密钥，选择固定系统提示词和调用上限，通过 `AiChatClient` 请求 OpenAI 兼容的 Chat Completions 接口。服务启动仅需模型配置和内部令牌，无数据库依赖。

## 启动

单库与四库 Compose 均默认关闭 AI。选择远程模式时，将 `ai` 加入原有 `COMPOSE_PROFILES` 列表并设置 `CODENEXUS_AI_MODE=remote`。例如四库站点使用 `COMPOSE_PROFILES=cluster,ai`，保留已有的数据库与 Streams 服务。[部署说明](v2.0.0-refactor.md)

使用 `openssl rand -hex 32` 生成专用令牌，通过两个进程各自的环境注入同一份 `CODENEXUS_AI_TOKEN`。它至少包含 32 个可见 ASCII 字符，须与模型密钥及其他服务令牌分开。Web 和 AI 共享主机或网络命名空间。

| 进程 | 环境变量 | 取值 |
| --- | --- | --- |
| AI | `CODENEXUS_AI_BIND` | 默认 `127.0.0.1:8085`，仅回环 IP |
| AI | `CODENEXUS_AI_ENDPOINT` | 完整模型 URL，例如 `http://127.0.0.1:11434/v1/chat/completions`。公网模型须用 HTTPS |
| AI | `CODENEXUS_AI_MODEL` | 实际模型名 |
| AI | `CODENEXUS_AI_API_KEY` | 仅注入 AI 进程。免鉴权模型可省略 |
| Web | `CODENEXUS_AI_MODE` | `remote` |
| Web | `CODENEXUS_AI_URL` | `http://127.0.0.1:8085`，显式回环 IP 和端口，省略末尾斜杠 |
| Web | `CODENEXUS_AI_DAILY_REQUEST_LIMIT` | 每账户每 UTC 日默认 100 次，0 表示拒绝调用 |

运行 `cargo run --release --locked --bin codenexus-ai`，使用 `curl -fsS http://127.0.0.1:8085/healthz` 检查进程是否返回 `ok`，再按现有方式启动 Web。探活只检查进程。Web 的 `/v2/ai/status` 反映配置状态，远程模式以 `codenexus-ai` 显示模型标识。

`disabled` 显式禁用。使用 `local` 或省略模式时，Web 按旧配置直连模型，支持 `CODENEXUS_AI_{ENDPOINT,MODEL,API_KEY}` 和旧的 `CODENEXUS_WEB_ANALYSIS_*` 回退变量。全部省略时禁用。远程配置缺失或非法时 Web 报配置错误，服务故障时直接走各业务的降级路径。

## 内部接口

`POST /v1/chat` 使用 `Authorization: Bearer <CODENEXUS_AI_TOKEN>`。请求 JSON 仅含 `operation` 和对象 `payload`，后者为 Web 构造的模型输入。成功返回模型消息正文，由 Web 解析并校验业务字段。课堂分析只传汇总和受控标签，Web 校验证据引用。

| operation | 时限 | 最大输出 token | 模型响应上限 |
| --- | ---: | ---: | ---: |
| draft / variants | 30 秒 | 3200 | 256 KiB |
| hint | 20 秒 | 1200 | 48 KiB |
| analysis | 10 秒 | 1500 | 64 KiB |
| polish | 20 秒 | 1000 | 48 KiB |

服务并发上限 4，读请求体限 5 秒、256 KiB。错误响应为空，401 表示鉴权失败，400/408/413 表示请求错误、读取超时或超限，503 表示满载，422 表示模型响应格式异常，502/504 表示上游失败或超时。

Web 按已准入的调用扣减配额，每道变式单独扣一次，失败也消耗额度。课堂缺少可用证据时跳过调用。服务离线时，草稿与提示返回失败状态，课堂保留统计，讲评返回规则生成的 Markdown，变式保留目录候选和已生成结果。

## 本地验收

准备 Docker 和本地 `postgres:16-alpine` 镜像，执行以下命令。脚本使用临时数据库和回环模拟模型，覆盖五条 Web 路径、权限、跨重启配额、满载、上游异常、进程停机与模式切换。

```sh
cargo build --release --locked --bin codenexus-ai --bin codenexus-web --bin codenexus-init --bin codenexus-status
python3 scripts/verify_ai_service.py
```
