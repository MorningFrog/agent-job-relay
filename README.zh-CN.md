<div align="center">
<img src="./assets/icons/agent-job-relay.svg" alt="icon" width="200"/>
<h1>AgentJobRelay</h1>

Stop wasting AI tokens waiting for long-running jobs.

别再把 AI Token 浪费在等待耗时任务上。

[English](README.md) | 简体中文
</div>

AgentJobRelay 让耗时命令和常驻后台服务独立于 AI 聊天连接运行，持久保存日志与结果，并在宿主支持时自动通知发起任务的聊天——无需 Agent 反复轮询。

## 核心功能

- **持久后台任务与本地服务：** 运行构建、测试、训练、数据处理，或长期运行的本地服务（例如用户要求用网页展示效果时启动的预览 Web 服务器），关闭聊天或面板后仍持续运行，且方便随时查看日志与干净终止。
- **[Codex 实时进度](docs/usage.md#follow-a-job-in-codex)（需 Relay 0.3.0 或更高版本）：** 一次前台工具调用即可跟踪已有任务，中断等待不影响任务执行。
- **同聊天通知与续接：** 将结果和告警投递回发起任务的聊天。Relay 0.3.2 及以上版本支持在 [Codex 持续模式（Persistent）](docs/usage.md#use-codex-persistent-mode) 的当前轮次中等待结果。只有活动的原生 Goal 需要暂停。
- **Goal 等待与中途反馈：** 经一次限定范围的授权后，在后台任务期间暂停活动的 ChatGPT Desktop Goal，按需接收有界阶段／步数／指标或阈值汇报，任务结束后自动恢复原 Goal。见 [Goal 等待](docs/goal-waiting.md) 与[中途反馈](docs/progress.md)。
- **批量提交、DAG 工作流与排队** — 一次提交 1–16 项独立任务或带多前置 `after` 依赖与合并唤醒的原子化 DAG 工作流，支持逐项安全重试。Relay 0.5.0 及以上版本支持按任务类型和远程目标[独立排队、调整上限](docs/usage.md#execution-slots-and-fifo-queue)。
- **[任务管理器](docs/runtime-monitoring.md)** — 在终端或 Web 面板（支持英文与简体中文）中实时查看输出、搜索历史任务与保留日志、配置监控规则以及停止任务。Relay 0.4.0 及以上版本支持[按会话分组、按类型筛选并批量停止选中的任务](docs/runtime-monitoring.md#review-and-stop-several-tasks)。
- **远程任务与 CI 观察：** 通过 SSH/stdio 在固定身份的远端运行时启动或附加命令、将远端告警直接回传原聊天，或只读观察固定的 GitHub Actions attempt。见[远程任务](docs/remote-execution.md)。
- **[额度管理](docs/usage.md#weekly-quota-reminders)（需 0.2.0 或更高版本）：** 对比 Codex 和 Antigravity 各周期的剩余额度，按距离周重置的时间和剩余百分比设置多条提醒。
- **Codex 会话恢复（实验性）：** 账户额度恢复后自动续接已启用的聊天，或在额度耗尽时预先排队新的普通／Goal 聊天文本与图片。见 [Codex 会话管理](docs/codex-sessions.md)。
- **[本地 AI 任务委托](docs/ai-delegation.md)（需 0.1.34 或更高版本）：** 查询 Codex、Antigravity、Claude Code 提供的模型。经用户授权，可将任务交给独立 CLI 会话并检查结果。Claude 模型发现需要可选的 Agent SDK。Git 变更在执行后核查。
- **[文档与技能改进](docs/insights.zh-CN.md)** — 选一条 Codex 会话生成本地摘要，或先核对发送内容，再请 AI 给出建议。仅采纳不会改文件，实际修改需另外核对并授权。新版网页流程需 Relay 0.8.0+（`ajr insights` 命令需 0.6.0+）。
- **自动数据维护：** 自动归档已完成历史、滚动保留校验备份并监控磁盘余量，同时保护活动任务与既有记录。见[数据维护](docs/data-maintenance.md)。

## 快速开始

在线安装需要 **Node.js 20+/npm** 和网络，并将 npm 全局命令目录加入 `PATH`。ChatGPT Desktop / Codex 还需要 **Codex CLI 0.180.0+** 和 **Git**（Desktop 需本地执行环境）。无需 Rust 编译器。PowerShell 命令、GitHub Release ZIP、离线包及[源码安装](docs/source-install.zh-CN.md)见[安装指南](docs/installation.md)。

### ChatGPT Desktop / Codex

```bash
npm install --global --ignore-scripts --registry=https://registry.npmjs.org agent-job-relay-runtime@latest
ajr update
```

1. 重启或重连 ChatGPT Desktop / Codex。
2. 打开 **Plugins**，启用 **AgentJobRelay**，并在本地聊天中选择 `agent-job-relay@agent-job-relay`。
3. 让 Agent 调用 `job_doctor` 验证 MCP 连通性。

### 仅使用终端与 Web UI

```bash
npm install --global --ignore-scripts --registry=https://registry.npmjs.org agent-job-relay-runtime@latest
ajr ui
```

`ajr` 默认使用在线 ChatGPT/Codex 的数据目录。

## 日常使用

### 在 Agent 中使用

在本地聊天中选择 **AgentJobRelay**，直接用自然语言描述任务即可，无需提供程序路径或会话 ID：

> 后台运行这个项目的测试套件，完成后告诉我结果。

> 用 AgentJobRelay 在后台启动一个本地预览 Web 服务器展示这个网页效果，方便之后随时停止。

> 用 AgentJobRelay 让 Gemini 4 Neon High 只读审阅 README 和界面文案并返回改写稿。等全部稿件返回后再修改文件。

> 打开 AgentJobRelay 的任务面板，让我查看正在运行的任务。

插件会绑定当前聊天、提交任务，并在宿主支持时于聊天旁打开任务面板。Agent 可结束回合等待通知，也可在持续模式下继续处理独立工作。运行 `ajr instructions` 可查看已安装版本的 Agent 操作指引。长任务可要求按里程碑汇报，也可明确指定“仅结束时通知”。见[提示词示例](docs/test-prompts.zh-CN.md)（[English](docs/test-prompts.md)）与[使用指南](docs/usage.md)。

### 命令行与 Web UI

```bash
ajr ui                                         # 打开内置 Web 面板（英文 / 简体中文）
ajr start --title "项目检查" -- cargo check     # 提交后台任务
ajr list                                       # 按时间从早到晚列出任务
ajr inspect <job-id>                           # 查看状态、规则与输出尾部
ajr logs <job-id> --follow                     # 实时查看输出（Ctrl-C 仅退出查看）
ajr search --text "tests" --status failed      # 搜索热历史与归档历史
ajr stop <job-id>                              # 优雅停止任务或本地服务
```

首次提交任务时会自动启动守护进程。在 Web UI 中，可从页头切换英文／简体中文、实时查看终端输出、管理持久监控规则，以及通过 **Codex 会话 → 延迟发送** 在额度耗尽时预排图文消息。见[命令参考](docs/commands.md)与[监控指南](docs/runtime-monitoring.md)。

> **注意：** 命令以当前用户的系统权限执行（非沙箱）。任务完成、宿主接收（`accepted_by_host`）与实际观察到 Agent 续接是三项独立状态，详见[当前限制](docs/limitations.md)与[安全边界](docs/security.md)。

## 更新与卸载

更新 Relay 前请先运行 `codex --version`。Relay 只比较主版本号、次版本号和补丁号，**0.180.0** 的所有预发布版均满足要求。若数字版本低于 **0.180.0**，请先运行 `codex update` 升级 Codex。在线安装可使用以下命令。

| 操作 | 预览 | 执行 |
|---|---|---|
| 更新 CLI 与插件 | `ajr update --dry-run` | `ajr update`（加 `--pre-release` 可更新至 `rc` 预发布版） |
| 卸载 CLI 与插件 | `ajr uninstall --dry-run` | `ajr uninstall` |

操作完成后请重启或重连宿主。`ajr uninstall` 始终保留任务历史、日志与备份；有活动任务时会拒绝卸载，除非显式传入 `--force` 先停止任务。离线包及旧版 CLI（< 0.1.14）请见[更新指南](docs/updating.md)与[卸载指南](docs/uninstalling.md)。

## 平台与宿主支持

| 平台 / 宿主 | 支持状态 | 说明 |
|---|---|---|
| Linux x86_64 (glibc) | 已发布 | 原生运行时、CLI、MCP、内置 Web UI 及 npm／离线包 |
| Windows x86_64 | 已发布 | 原生运行时，支持自动本地启动守护进程；Desktop 续接在 Full access 下已验证 |
| macOS ARM64 (Apple Silicon) | 实验性 | 用户已在 0.1.28 上验证任务续接；目前仅通过[开发构建](docs/macos-arm64.md)提供 |
| ChatGPT Desktop (Linux / Windows) | 已验证（实验接口） | 通过宿主私有接口实现同聊天续接，详见[实测记录](docs/live-e2e.md) |
| Codex CLI | 支持（仅收件箱） | 提供完整 MCP 工具与持久收件箱，不自动续接模型 |
| Claude Code | 开发框架（仅收件箱） | 欢迎社区测试与 PR，暂不支持自动续接 |

Intel macOS 与其他 ARM 平台暂不支持。具体能力与版本验证边界见[功能与支持](docs/features.md)和[实测记录](docs/live-e2e.md)。

## 文档导航

查看完整 **[文档导航 / Documentation Index](docs/README.md)**，或按需直达：

| 我想…… | 阅读指南 |
|---|---|
| 安装、配置 Windows 或从源码构建 | [安装指南](docs/installation.md)、[Windows](docs/windows.md)、[源码安装](docs/source-install.zh-CN.md)（[English](docs/source-install.md)） |
| 运行任务、批量提交、远程任务或 Goal 等待 | [使用指南](docs/usage.md)、[命令参考](docs/commands.md)、[Goal 等待](docs/goal-waiting.md)、[远程任务](docs/remote-execution.md) |
| 监控输出、配置规则或管理 Codex 会话 | [监控与 Web UI](docs/runtime-monitoring.md)、[中途反馈](docs/progress.md)、[Codex 会话](docs/codex-sessions.md) |
| 把 Codex 会话中的经验写入文档或技能 | [文档与技能改进](docs/insights.zh-CN.md)（[English](docs/insights.md)） |
| 复制现成的测试提示词 | [简体中文提示词](docs/test-prompts.zh-CN.md) · [English prompts](docs/test-prompts.md) |
| 更新、卸载、备份或排查故障 | [更新指南](docs/updating.md)、[卸载指南](docs/uninstalling.md)、[数据维护](docs/data-maintenance.md)、[故障排查](docs/troubleshooting.md) |
| 查看支持边界、实施进度或变更记录 | [功能说明](docs/features.md)、[当前限制](docs/limitations.md)、[实施状态](docs/IMPLEMENTATION_STATUS.md)、[实测记录](docs/live-e2e.md)、[路线图](docs/TODO.md)、[变更记录](CHANGELOG.md) |
| 参与贡献、运行测试或了解架构 | [贡献指南](CONTRIBUTING.md)、[测试指南](docs/testing.md)、[架构说明](docs/architecture.md)、[协议参考](docs/protocol.md)、[安全说明](docs/security.md)、[发布指南](docs/release.md) |

## 参与贡献与许可证

欢迎社区测试和 PR——尤其欢迎 Claude Code 以及更多宿主版本的验证。项目通过 npm 与自建插件市场分发（独立于官方插件目录）。采用 [MIT](LICENSE) 许可证。
