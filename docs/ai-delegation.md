# AI 任务委托 / Agent delegation

[文档导航](README.md) · [实施清单](TODO.md#ai-task-delegation) · [实现与验证边界](IMPLEMENTATION_STATUS.md)

## 在聊天中委托

安装并启用 0.1.35 或更高版本的插件后，可以直接说「让 Gemini 4 Neon High 整理项目文档和界面文案」。宿主模型自行选择技能，无法保证每次命中。需要指定执行方式时，可以这样说。

> 用 AgentJobRelay 让 Gemini 4 Neon High 精简项目文档，改写中英文界面文案，让普通用户更容易看懂。只读查看相关文件，用文件工具读取原文，不执行终端命令。直接返回改写稿。等所有任务结束后再由你审校、应用和验证。

原 Agent 负责选择用户授权的模型和范围、交接必要上下文、审查改动并按授权提交。主聊天的模型和账户设置不变。原聊天续接、CLI 进程退出、模型答复和 Git 核查分别记录。

0.1.34 已支持委托和结果摘要。下文的默认值、独立只读工作树、完整答复和专用委托技能需要 0.1.35 或更高版本。

Codex 委托要求所选 CLI 为 0.180.0 或更高版本（含 0.180.0 的所有预发布版）。新会话与固定会话续接都使用原生 `--effort`，沙箱任务指定 `--approvals-reviewer user`，无人值守时需要人工批准的请求会被拒绝。新会话通过 `--no-read-memories` 和 `--no-subagents` 请求跳过记忆读取并默认关闭子 Agent，后者受 Codex 功能配置影响，不能作为隔离保证。续接沿用原会话设置。只提取最后一轮的最终答复或未标阶段的答复，忽略中途说明。用量来自 CLI 事件，续接可能包含此前用量。

独立 Codex CLI 没有 Desktop 工具端点时，使用插件启动器执行 `ai delegate --wait`，再用 `ai transcript <job-id>` 取回答复。Desktop 通过实际聊天终端绑定，再用共享 MCP 提交。若绑定成功后 MCP 提示找不到会话，请核对两端使用的安装和状态目录。只在终端设置 `AJR_STATE_DIR` 可能导致两端读取不同的数据库。先查清原任务是否被接收，再决定是否重试。

## 查询本地模型

以下命令需要 `ajr` 0.1.34 或更高版本。从源码试用时，先完成[源码构建](source-install.md)，将命令中的 `ajr` 换成 `./target/release/agent-job-relay --state-dir "$PWD/.tmp/ai-demo"`，并在同一目录运行。独立状态目录可避免升级日常使用的任务库。0.1.34 至 0.4.1 使用 SQLite v17，0.5.0 使用 v18，0.6.0 和 0.7.0 使用 v19，当前源码使用 v20，旧版本无法打开升级后的任务库。

Relay 0.5.0 及以上版本为 AI 委托提供[独立队列](usage.md#execution-slots-and-fifo-queue)，默认可并行 8 项、额外等待 8 项。每种工具默认最多接收 2 项未结束任务，包含排队中的任务。会话、工作区和授权限制仍然生效。

在 Web 的[额度管理](usage.md#weekly-quota-reminders)页可查看 Codex 和 Antigravity 的额度、开启 Antigravity 定时查询并设置多条周重置提醒。默认在重置前 24 小时内、剩余至少 50% 时提醒。各条规则可单独设置小时、分钟和剩余百分比。

运行 `ajr ai list` 查看安装实例，`ajr ai models --tool agy --model "Gemini 4 Neon Extra High"` 查询指定型号，`ajr ai doctor` 强制刷新诊断。可使用 `--instance` 固定安装。MCP 对应 `ai_tools`、`ai_models`。目录按实例和配置环境缓存 15 分钟，切换账号后请加 `--refresh`。显式刷新还会尝试读取 Codex 和 agy 额度窗口，缺少可靠数据时显示未知。配置文件由各 CLI 管理，配置环境指纹无法证明账户身份。

`ajr ai configure --tool agy --path <absolute-executable> --allow gemini-4-neon-xhigh` 整体替换该工具策略，省略的选项复位。仅选择可信程序，Windows 使用原生 exe。策略和目录位于所选状态目录的 `ai-catalog.sqlite3`，不随任务库备份迁移。Claude 自动发现需要 Node 和从状态目录可解析的 `@anthropic-ai/claude-agent-sdk`，使用选中 CLI 和空输入流读取能力。缺少依赖时报告错误，不猜测型号。

## 设置默认值和单次权限

运行 `ajr ui`，进入「AI 任务委托」，选择工具，在页首的「工具设置」中选择默认模型、推理强度和权限等级，点击「保存设置」。新任务会预选这些值。当前草稿如已单独选择其他值，可点击「恢复已保存的默认值」，保留任务内容。部分工具把推理等级编码在模型 ID 中，需直接选择相应型号。核对本次模型和权限后再授权。切换工具或修改任务会清除授权。

终端可用以下命令设置。注意 `configure` 整体替换工具策略，已有路径、白名单、并发及任务偏好需一并传入。

```bash
ajr ai configure --tool agy --default-model gemini-4-neon-high --default-effort high --default-permission read-only
ajr ai delegate --tool agy --file README.md --prompt "返回 README 精简稿" --wait
```

CLI 新任务省略型号时使用该工具的默认型号和强度。显式型号和任务偏好自行选择强度，`--effort` 可单次指定。未配置型号或解析失败时需重新选择。普通单目标 CLI 委托默认使用 `--mode configured`，未设置权限时只读。MCP 的 `task.mode` 省略时始终只读，授权使用保存的权限时可指定 `configured`。显式工作区模式和 `--permission`（MCP 为 `task.permission`）必须一致。新设置不改变已接收的任务或相同幂等键的重试。

| 权限值 | 适用工具 | 行为 |
|---|---|---|
| `read-only` | 全部 | 使用工具的只读或计划模式，结束后核查 Git 差异。agy 的计划模式依赖斜杠命令展开，不能强制限制写入 |
| `edit` | 全部 | 允许编辑。Codex 使用 workspace-write，agy 使用 accept-edits，命令仍可能需要批准 |
| `sandbox-edit` | agy | 允许编辑并请求在[终端沙箱](https://antigravity.google/docs/sandbox/)中自动批准命令。沙箱不可用或工具要求确认时仍可能被拒绝 |
| `full-access` | Codex | [Full access](https://developers.openai.com/codex/cli/reference/)，由 `exec --dangerously-bypass-approvals-and-sandbox` 同时设置 `danger-full-access` 和 `never` |
| `turbo` | agy | [Turbo](https://antigravity.google/docs/learn/permissions-and-unattended-runs/)，使用 `--dangerously-skip-permissions`，工具的明确拒绝规则仍生效 |

**Full access 和 Turbo 会移除沙箱保护，命令可能影响仓库外的文件。** 只在可信且已隔离的环境中使用。保存为默认值仅供预选。Web 提交时须明确授权所示权限，CLI 或 MCP 必须在本次任务中显式传入对应权限值。遇到命令被拒不会自动放宽权限或重新执行。委托中的提示只引导工具行为，不能强制限制文件或网络访问。

[文档与技能改进](insights.zh-CN.md)的分析副本和普通目录采用文件快照核查。Codex 在这类任务中使用一次性的 `--skip-git-repo-check`，不保存项目信任，也不改变所选沙箱权限。

## 提交与验收

在有初始提交且干净的 Git 根目录运行。先查看 `ajr ai models --tool agy`，确认当前 CLI 提供所选模型。以下示例明确授权编辑两份文档。可用 `--prompt -` 从标准输入读取提示词，避免进入调用者的命令行历史。

```bash
ajr ai delegate --tool agy --model gemini-4-neon-xhigh --mode workspace-edit --write-path README.md --write-path README.zh-CN.md --prompt "润色中英文 README，保留技术事实及命令。" --key docs-review-1 --wait
git diff --check
git diff -- README.md README.zh-CN.md
```

使用 `--context` 说明已完成的工作和验收标准。提示和上下文分别限制为 32 KiB 和 16 KiB，按 UTF-8 字节计。长文用 `--file`（MCP 为 `task.files`）引用项目内的文件。参考和可写文件合计最多 64 条，完整任务规格最多 64 KiB。`--write-path` 要填写具体文件，目录不会自动展开。`--base-commit "$(git rev-parse HEAD)"` 要求开始时仍在指定的提交上。编辑模式下省略 `--write-path` 会允许整个工作区的改动。需要子任务自行提交时须另行明确授权并传入 `--git-commit`。保存并审查编辑结果后，由原 Agent 按用户授权决定是否提交。

`--wait` 供终端用户前台等待，省略后返回任务回执。Desktop 使用实际终端的 `connect` 和 MCP `ai_delegate`，沿用[原始 Goal 等待流程](goal-waiting.md)。`job_start` 和 `job_start_batch` 也接受 `command.kind=agent`、`command.task`、非空幂等键和超时。调用者只能在实际用户授权时声明 `task.user_authorized=true`。相同请求可指定 `request_id` 和 `job_limit`（1–64），首次接收固定原会话、目录和次数，使用相同内容重试同一幂等键不会消耗额外次数。未提供请求 ID 时按单次显式调用处理。默认每工具最多两个未结束任务，超限拒绝。调用方须保留原请求 ID 和幂等键，发送结果不明时查询原任务。

`ajr inspect <job-id> --json` 下的 `job.ai` 保存选定实例、型号、结构化结果、目标会话、用量及 Git 证据。主 Agent 负责审查结果和提交。CLI 的运行环境按工具筛选，提示和结果仍可能进入本地任务库、第三方日志及云端。仅在信任本地程序、配置、插件、仓库和模型服务时使用。授权声明依赖可信调用方；子进程标记防止普通嵌套调用，不构成同用户进程的安全边界。只读使用 CLI 原生只读或计划模式，文件清单、提交许可和只读差异通过 Git 事后核查，不覆盖忽略文件、临时改动或仓库外操作。要求强制路径隔离时不得使用这些模式。

## Web 管理与并行编辑

运行 `ajr ui`，打开「AI 任务委托」后，可先搜索与当前 Antigravity 安装匹配的缓存目录。过期时会自动更新，更新成功后才可授权。切换工具后返回会复用仍在进行的模型查询。默认 Antigravity 安装与「额度管理」共享额度查询，点击「刷新模型」时两者分别更新，模型列表无需等待额度结果。首次无缓存时仍需等待 `agy models` 返回。

展开「高级设置」可启停工具、固定默认安装、设置并发数、模型允许清单和任务偏好。每行填写一个 `任务=模型`，同一任务只能设置一次。浏览器只能选择已发现的程序。Web 手动提交没有原聊天唤醒绑定。

1. 选择安装实例，输入模型名称或 ID。例如，若当前 agy 提供该型号，输入 `Gemini 4 Neon Extra High` 应能找到 `gemini-4-neon-xhigh`。
2. 选择模型，输入 Git 根目录的绝对路径或从最近任务的目录中选择，核对路径后填写任务说明。只读模式会隐藏编辑清单，提交时不带可写路径。编辑模式下，留空意味着允许编辑整个工作区。
3. 按需展开「参考文件和上下文」，每行填写一个项目相对路径。字节计数按 UTF-8 计算。任务说明超过 32 KiB、上下文超过 16 KiB 或两类文件路径合计超过 64 条时，页面会提示并阻止提交。
4. 核对任务后勾选授权，点击「开始委托」。提交成功后应打开新任务详情。运行期间可查看日志或停止任务。
5. 在任务「输出」中展开「委托输入」查看任务说明、传入的上下文和文件路径。结束后展开「最终答复」查看或复制正文。即使工作区核查失败，也可审阅保留的答复。展开「委托详情」核对模型、权限回执、会话、Git 版本及用量。核查不通过时请先检查实际差异。

从「最近委托」可直接打开当前已加载任务中的最多五条 AI 委托。需要更早的记录时，在「任务概览」中搜索。

`ajr ai transcript <job-id>` 输出原始任务字段和保留的最终答复。MCP `ai_transcript` 按 `next_cursor` 分页，设 `include_input=true` 可同时读取任务输入。显示范围限于提交给 Relay 的内容和 CLI 公开的最终文本，不包含工具追加的内部上下文。若日志缺失、超出保留范围或格式不完整，请查看诊断及保留日志。已发布的 0.1.34 可在 `ajr inspect <job-id> --json` 的 `job.command.task` 查看输入，使用 `ajr logs <job-id> --export <new-file>` 导出原始输出。

在面板内切换页面会保留任务草稿。返回「AI 任务委托」、切换模型或修改任务参数后需要重新授权。草稿只保留在当前页面内存中，刷新页面、更换访问凭据或点击「清空草稿」都会移除任务内容。提交成功会清除已发送的草稿，延迟到达的回执不会覆盖新输入。

并行只读任务共享当前工作区时，须等所有任务结束后再写文件或提交。Git 只能发现变化，无法判断是谁改动的。需要同时写文件时，用 `--mode isolated-read-only` 或在只读权限下勾选「使用独立 Git 工作树」。

`--mode isolated` 和 `--mode isolated-read-only` 在项目同级目录创建以 Run ID 命名的独立 detached worktree，仅包含基准提交。前者允许并行编辑，后者用于只读审阅。结果中的 `ai.target.worktree` 是实际路径。保留工作树供人工审查，不自动合并或删除。审查时同时查看未跟踪文件并比较基准提交；确认已保留需要的改动且工作树干净后，用 `git worktree remove <worktree>` 移除。多个 worktree 共享 Git 对象及部分配置，不能作为安全沙箱。

## 多轮、偏好和候选

```bash
ajr ai continue --previous-job <completed-job-id> --prompt "再次检查先前的结论。" --key review-2 --wait
ajr ai configure --tool agy --prefer review=gemini-4-hydrogen-low
ajr ai delegate --tool agy --preference review --prompt "只读审查 README。" --key review-3
```

追加任务须使用上一轮的原始项目目录、发起会话和模式；编辑或独立工作树须再次指定原 `--mode`，特殊权限也须再次指定同一 `--permission`。MCP 用 `ai_continue`，在 task 中指定 `previous_job` 并省略 target。独立工作树必须先审查并提交已有改动。安装实例、可执行文件标识、配置环境或会话回执不匹配时停止。仅使用已成功任务返回的精确目标会话 ID，无法跨 CLI 搬运会话。CLI 可能在相同配置环境中更换账号，需由用户确保原账号和会话仍受信任。

仅当用户授权备用目标时，追加一个或多个 `--alternative '{"tool":"codex","model":"<model-id>","effort":"low"}'`，MCP 对应 `task.alternatives`。按顺序检查目录和策略，只在接收前选择。启动后即使额度耗尽、进程退出或传输失败也不自动改用其他模型。任务偏好通过 `task.preference` 代替主目标的 model。成本与能力排序由用户决定。并行审查用 `job_start_batch` 提交独立只读任务，逐项保存结果和失败原因。

## 新 CLI 接入

内置 Codex、agy、Claude Code。Claude 目录可能只提供别名，安装对应 SDK 后用 `ajr ai doctor --tool claude` 验证。SDK 可在专用状态目录中通过 `npm install --prefix <state-dir> --ignore-scripts --no-audit --no-fund @anthropic-ai/claude-agent-sdk` 安装。若需要全新的状态目录，先用所选 profile 运行 `ajr ai list` 创建私有目录。

可通过 `ajr ai configure --tool custom --path <absolute-executable>` 注册一个受信任的本地适配程序。程序必须支持 `--version` 和 `models --json`，后者输出如 `[{"id":"tiny","name":"Tiny","provider":"local","efforts":["low"]}]`。运行时接收 `run --model <id> --mode read-only|workspace-edit`，可带 `--effort <level>` 和 `--session <uuid>`，从 stdin 读取 UTF-8 任务，完成时以零退出码和单个 JSON 对象返回，例如 `{"success":true,"model":"tiny","summary":"done","usage":{"input_tokens":12,"output_tokens":2}}`。可选字段有 `session_id`（规范 UUID）和 `cost_usd`。工具必须自行实现权限边界。不要注册来自不可信项目的程序。
