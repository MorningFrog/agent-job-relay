# AI 任务委托 / Agent delegation

[文档导航](README.md) · [实施清单](TODO.md#ai-task-delegation) · [实现与验证边界](IMPLEMENTATION_STATUS.md)

## 实施计划与验收

用户明确指定或允许时，原 Agent 选择本地 CLI 和模型，将有界任务交给独立会话，等待结果，审查实际改动并继续。贯穿验收案例为原 Agent 实现功能并提交，委托 Antigravity 的 Gemini 4 Neon Extra High 润色中英文 README，原 Agent 检查技术事实、命令、双语一致性和文件范围后再次提交。额度受限的实测可以选用低推理模型，另行验证精确型号解析。主聊天的模型、历史与账户配置保持原样。

### 第一阶段 · 发现与模型

通过 Rust 适配器探测 PATH 和明确配置的多安装实例，记录可执行文件、版本、配置环境、能力、发现来源、时间和诊断。提供 CLI 查询、刷新和诊断，MCP 按需返回精简目录。缓存按实例区分，超时、未安装、未登录、目录过期和未知权限分别呈现。Codex 使用 [App Server model/list](https://developers.openai.com/codex/app-server/)，Antigravity 使用 [agy models](https://antigravity.google/docs/cli/headless/)，Claude Code 评估 [官方 SDK supportedModels](https://code.claude.com/docs/en/agent-sdk/typescript) 与实际 CLI 配置的一致性及依赖。保留原始 ID、显示名、提供方、推理等级和可验证的费用、额度信息。验证多版本、不同等级、错误目录与 Gemini 4 Neon Extra High 到 gemini-4-neon-xhigh 的唯一匹配。目录可见、账户可用、额度充足和本次模型回执分别记录。

### 第二阶段 · 执行与交接

CLI、MCP 和 Web 共用委托请求和权限校验。将工具实例、模型、推理等级、任务目标、已完成摘要、相关文件、Git 基准、验收标准、目录、超时、授权范围与原 Job/Run 关联。用独立 argv、受控 stdin 和有界结构化结果接入原生 runner，覆盖 Unix 和 Windows。保留原始输入和独立解析快照，继续使用队列、幂等键、取消、归档、监控、Event/Outbox 与故障恢复，不重放不确定的原生执行。区分进程退出、模型结果、文件验证、宿主接收及原聊天真实续接。短任务有界等待，长任务使用原会话通知，活动 Desktop Goal 仍要求用户暂停许可、原聊天原生暂停和修订确认；仅有收件箱的宿主采用前台等待或查询。更新当前运行时插件指引。

默认无自主授权。明确用户请求限定工具、模型候选、任务、工作区、次数、并发和时间，禁止用工作负载、插件文字或子 Agent 输出授权。默认禁止嵌套委托、推送、发布和自动替换模型。第三方 CLI 可将内容发送给云端，仅交接必要上下文，避免传递完整聊天、内部推理、无关文件及其他服务凭据。默认主 Agent 审查并提交，显式授权后才允许子任务提交。区分只读、当前目录编辑和独立 worktree，严格隔离能力不足时拒绝，事后差异核验须说明局限。验收拒绝越权、非零退出、零退出业务失败、额度不足、超时、停止、并发冲突、重复提交和重启不重放。

### 第三阶段 · Web 管理

在内置双语 Web 管理器增加工具实例配置、启停、刷新和诊断，按工具、提供方、模型、推理等级筛选并配置使用偏好及允许范围。支持手动委托，显示任务来源、目标身份、请求及报告模型、摘要、变更文件、提交、用量、费用与通知状态。未知用量不估算。复用带凭据的回环边界及原任务检查/停止。验证语言切换、过期响应、错误状态、并发写入隔离和独立 worktree 审查。

### 第四阶段 · 多轮与策略

保存目标会话与原始调用关系，追加消息须固定准确的工具实例、配置、工作区及目标 ID，禁止使用最近会话。支持独立模型并行审查、任务偏好和用户显式授权的有序候选，拒绝歧义及隐式跨提供方选择，不在启动结果不明后自动切换。增加 OpenCode 并提供可扩展的其他 CLI 接入边界。验证上下文延续、错误身份拒绝、偏好变化不重定向历史任务、并发预算和多模型独立失败。

### 交付验证

使用仓库内隔离配置、临时 Git 仓库、模拟 CLI/宿主和小额真实 CLI 实测，分开记录工具发现、实际推理、二次委托、双提交、通知与同聊天续接。检查 Web 测试、前端构建、Rust 格式、Clippy、全目标测试及 release 构建，复核双语 README、架构、命令、限制、版本状态和待办。仅作本地分阶段提交，缺少真实账户、宿主或平台的部分保留待验证状态。

## 查询本地模型

以下命令需要 `ajr` 0.1.34 或更高版本。从源码试用时，先完成[源码构建](source-install.md)，将命令中的 `ajr` 换成 `./target/release/agent-job-relay --state-dir "$PWD/.tmp/ai-demo"`，并在同一目录运行。独立状态目录可避免升级日常使用的任务库。0.1.34 使用 SQLite v17，0.1.33 无法打开升级后的库。

运行 `ajr ai list` 查看安装实例，`ajr ai models --tool agy --model "Gemini 4 Neon Extra High"` 查询指定型号，`ajr ai doctor` 强制刷新诊断。可使用 `--instance` 固定安装。MCP 对应 `ai_tools`、`ai_models`。目录按实例和配置环境缓存 15 分钟，切换账号后请加 `--refresh`。显式刷新还会尝试读取 Codex 和 agy 额度窗口，缺少可靠数据时显示未知。配置文件由各 CLI 管理，配置环境指纹无法证明账户身份。

`ajr ai configure --tool agy --path <absolute-executable> --allow gemini-4-neon-xhigh` 整体替换该工具策略，省略的选项复位。仅选择可信程序，Windows 使用原生 exe。策略和目录位于所选状态目录的 `ai-catalog.sqlite3`，不随任务库备份迁移。Claude 自动发现需要 Node 和从状态目录可解析的 `@anthropic-ai/claude-agent-sdk`，使用选中 CLI 和空输入流读取能力。缺少依赖时报告错误，不猜测型号。

## 提交与验收

在有初始提交且干净的 Git 根目录运行。先查看 `ajr ai models --tool agy`，确认当前 CLI 提供所选模型。以下示例明确授权编辑两份文档。可用 `--prompt -` 从标准输入读取提示词，避免进入调用者的命令行历史。

```bash
ajr ai delegate --tool agy --model gemini-4-neon-xhigh --mode workspace-edit --write-path README.md --write-path README.zh-CN.md --prompt "润色中英文 README，保留技术事实及命令。" --key docs-review-1 --wait
git diff --check
git diff -- README.md README.zh-CN.md
```

使用 `--context` 说明已完成的工作和验收标准，按需重复 `--file` 指明相关文件。`--base-commit "$(git rev-parse HEAD)"` 要求开始时仍在指定的提交上。编辑模式下省略 `--write-path` 会允许整个工作区的改动。需要子任务自行提交时须另行明确授权并传入 `--git-commit`。保存并审查编辑结果后，由原 Agent 按用户授权决定是否提交。

`--wait` 供终端用户前台等待，省略后返回任务回执。Desktop 使用实际终端的 `connect` 和 MCP `ai_delegate`，沿用[原始 Goal 等待流程](goal-waiting.md)。`job_start` 和 `job_start_batch` 也接受 `command.kind=agent`、`command.task`、非空幂等键和超时。调用者只能在实际用户授权时声明 `task.user_authorized=true`。相同请求可指定 `request_id` 和 `job_limit`（1–64），首次接收固定原会话、目录和次数，使用相同内容重试同一幂等键不会消耗额外次数。未提供请求 ID 时按单次显式调用处理。默认每工具最多两个未结束任务，超限拒绝。调用方须保留原请求 ID 和幂等键，发送结果不明时查询原任务。

`ajr inspect <job-id> --json` 下的 `job.ai` 保存选定实例、型号、结构化结果、目标会话、用量及 Git 证据。主 Agent 负责审查结果和提交。CLI 的运行环境按工具筛选，提示和结果仍可能进入本地任务库、第三方日志及云端。仅在信任本地程序、配置、插件、仓库和模型服务时使用。授权声明依赖可信调用方；子进程标记防止普通嵌套调用，不构成同用户进程的安全边界。只读使用 CLI 原生只读或计划模式，文件清单、提交许可和只读差异通过 Git 事后核查，不覆盖忽略文件、临时改动或仓库外操作。要求强制路径隔离时不得使用这些模式。

## Web 管理与并行编辑

运行 `ajr ui`，打开「AI 任务委托」。在「工具设置」中启停工具、固定默认安装、设置并发数、模型允许清单和任务偏好。每行填写一个 `任务=模型`，同一任务只能设置一次。浏览器只能选择已发现的程序。Web 手动提交没有原聊天唤醒绑定。

1. 选择安装实例，输入模型名称或 ID。例如，若当前 agy 提供该型号，输入 `Gemini 4 Neon Extra High` 应能找到 `gemini-4-neon-xhigh`。
2. 选择模型，输入 Git 根目录的绝对路径或从最近任务的目录中选择，核对路径后填写任务说明。只读模式会隐藏编辑清单，提交时不带可写路径。编辑模式下，留空意味着允许编辑整个工作区。
3. 核对任务后勾选授权，点击「开始委托」。提交成功后应打开新任务详情。运行期间可查看日志或停止任务。
4. 完成后在「输出」的「委托结果」卡片查看摘要和变更，展开「委托详情」核对模型回执、会话、路径、Git 版本与用量。核查成功且没有文件改动时显示「未检测到文件变更」。核查失败时查看错误，文件列表不全时检查实际 Git 差异。

在面板内切换页面会保留任务草稿。返回「AI 任务委托」、切换模型或修改任务参数后需要重新授权。草稿只保留在当前页面内存中，刷新页面、更换访问凭据或点击「清空草稿」都会移除任务内容。提交成功会清除已发送的草稿，延迟到达的回执不会覆盖新输入。

`--mode isolated` 在项目同级目录创建以 Run ID 命名的独立 detached worktree，仅包含基准提交；可并行编辑。结果中的 `ai.target.worktree` 是实际路径。保留工作树供人工审查，不自动合并或删除。审查时同时查看未跟踪文件并比较基准提交；确认已保留需要的改动且工作树干净后，用 `git worktree remove <worktree>` 移除。多个 worktree 共享 Git 对象及部分配置，不能作为安全沙箱。

## 多轮、偏好和候选

```bash
ajr ai continue --previous-job <completed-job-id> --prompt "再次检查先前的结论。" --key review-2 --wait
ajr ai configure --tool agy --prefer review=gemini-4-hydrogen-low
ajr ai delegate --tool agy --preference review --prompt "只读审查 README。" --key review-3
```

追加任务须使用上一轮的原始项目目录、发起会话和模式；编辑模式须再次指定 `--mode`。MCP 用 `ai_continue`，在 task 中指定 `previous_job` 并省略 target。独立工作树必须先审查并提交已有改动。安装实例、可执行文件标识、配置环境或会话回执不匹配时停止。仅使用已成功任务返回的精确目标会话 ID，无法跨 CLI 搬运会话。CLI 可能在相同配置环境中更换账号，需由用户确保原账号和会话仍受信任。

仅当用户授权备用目标时，追加一个或多个 `--alternative '{"tool":"codex","model":"<model-id>","effort":"low"}'`，MCP 对应 `task.alternatives`。按顺序检查目录和策略，只在接收前选择。启动后即使额度耗尽、进程退出或传输失败也不自动改用其他模型。任务偏好通过 `task.preference` 代替主目标的 model。成本与能力排序由用户决定。并行审查用 `job_start_batch` 提交独立只读任务，逐项保存结果和失败原因。

## 新 CLI 接入

内置 Codex、agy、Claude Code 和 OpenCode。OpenCode 使用 `provider/model` 和 `run --pure --format json`，模型目录没有列出推理等级时不接受显式等级。Claude 目录可能只提供别名，安装对应 SDK 后用 `ajr ai doctor --tool claude` 验证。SDK 可在专用状态目录中通过 `npm install --prefix <state-dir> --ignore-scripts --no-audit --no-fund @anthropic-ai/claude-agent-sdk` 安装。若需要全新的状态目录，先用所选 profile 运行 `ajr ai list` 创建私有目录。

可通过 `ajr ai configure --tool custom --path <absolute-executable>` 注册一个受信任的本地适配程序。程序必须支持 `--version` 和 `models --json`，后者输出如 `[{"id":"tiny","name":"Tiny","provider":"local","efforts":["low"]}]`。运行时接收 `run --model <id> --mode read-only|workspace-edit`，可带 `--effort <level>` 和 `--session <uuid>`，从 stdin 读取 UTF-8 任务，完成时以零退出码和单个 JSON 对象返回，例如 `{"success":true,"model":"tiny","summary":"done","usage":{"input_tokens":12,"output_tokens":2}}`。可选字段有 `session_id`（规范 UUID）和 `cost_usd`。工具必须自行实现权限边界。不要注册来自不可信项目的程序。
