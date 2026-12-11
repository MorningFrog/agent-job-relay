<div align="center">
<img src="./assets/icons/agent-job-relay.svg" alt="icon" width="200"/>
<h1>AgentJobRelay</h1>

Stop wasting AI tokens waiting for long-running jobs.

别再把 AI Token 浪费在等待耗时任务上。

[English](README.md) | 简体中文
</div>

让耗时命令独立于 Agent 连接运行，保存结果，并在宿主支持时通知发起任务的聊天。

## 可以做什么

| 能力 | 用途 |
|---|---|
| 持久后台任务 | 运行构建、测试、训练和数据处理，关闭聊天或查看器后仍可继续 |
| Goal 等待（实验性） | 一次限定范围的暂停批准，保留原 goal 恢复和删除保护。运行时 0.1.17+ 支持按需临时恢复、汇报并原生再次暂停的中间反馈；见[用法及宿主限制](docs/goal-waiting.md) |
| 有界排队 | 满额后默认 FIFO 排队，保留八个执行槽和逐任务排队期限，可显式禁用排队；见[使用指南](docs/usage.md#wait-for-an-execution-slot-0120) |
| 批量提交 | 通过 CLI/MCP 一次提交 1–16 个独立命令，逐项返回结果并支持安全重试，见[使用指南](docs/usage.md#submit-independent-commands-together-0112) |
| 远程任务 | 在固定身份的远端运行时启动或附加命令，或观察固定的 GitHub Actions attempt；运行时 0.1.20+ 新增远端规则直接反馈到原聊天，见[配置与边界](docs/remote-execution.md) |
| 中间反馈 | 结构化阶段、步数和指标，重复里程碑或阈值告警，以及有界 checker 示例；见[用法与边界](docs/progress.md) |
| 结果与历史 | 汇总原运行的终态，提供有界输出及按需查询的事件和日志 |
| 绑定会话的通知 | 将结果投递到发起会话，在宿主支持时续接聊天 |
| 本地任务面板 | 通过 CLI 或随包 Web UI 检查任务、设置输出/静默/时长规则并停止任务 |
| Codex 会话管理（实验性） | 额度恢复后接续已启用恢复的聊天。运行时 0.1.30 支持续接仍由 Desktop 持有的 Goal，也可为新的普通或 Goal 聊天预排任务和图片。[会话指南](docs/codex-sessions.md) |
| 数据维护 | 自动归档、滚动备份，以及显式恢复到新数据目录 |

**已发布运行时支持 Linux x86_64/glibc 和 Windows x86_64。** ChatGPT Desktop 同聊天续接已在两者上通过实验性私有接口验证，Windows 验证使用 Full access 权限。Codex CLI 和 Claude Code 开发框架提供收件箱，不会自动继续聊天。OpenCode V1 属于实验性支持，实际加载器已配合模拟模型验证。用户已在 macOS ARM64（Apple Silicon）上验证 AgentJobRelay 0.1.28 的任务接续功能。Mac 运行时仍为实验性支持，可通过[开发构建](docs/macos-arm64.md)使用。其他 ARM 平台仍不支持。能力说明见[功能与支持范围](docs/features.md)，已验证版本见[真实验证记录](docs/live-e2e.md)。

## 安装

在线安装需要 **Node.js 20+/npm**、网络，以及 PATH 中可用的 npm 全局命令目录。ChatGPT Desktop/Codex 还需要 **Codex CLI 和 Git**；Desktop 需要本地执行环境。无需 Rust 编译器，请使用当前用户可写的 npm 安装。[PowerShell 命令及其他安装方式](docs/installation.md)。

### ChatGPT Desktop / Codex

```bash
npm install --global --ignore-scripts --registry=https://registry.npmjs.org agent-job-relay-runtime@latest
ajr update
```

这两条命令安装全局 CLI 和匹配的市场／插件。随后重启或重连 Desktop/Codex，在 Plugins 中启用 **AgentJobRelay**，并在本地聊天中选择 `agent-job-relay@agent-job-relay`。先让它调用 `job_doctor` 确认 MCP 连通。预期结果及宿主要求见[安装指南](docs/installation.md#chatgpt-desktop--codex)。

### 仅使用终端和 Web UI

```bash
npm install --global --ignore-scripts --registry=https://registry.npmjs.org agent-job-relay-runtime@latest
ajr ui
```

`ajr` 使用在线 ChatGPT/Codex 的数据目录；`ajr opencode` 选择 OpenCode。原生离线安装使用其记录的启动器和数据目录。

### OpenCode V1

在 `opencode.json` 中添加以下条目，保留其他已有插件，然后重启 OpenCode：

```json
{
  "plugin": ["agent-job-relay-opencode-v1@latest"]
}
```

插件包含匹配的原生运行时。不要重复启用另一个 `agent_job_relay` MCP 条目。见 [OpenCode 配置与支持边界](docs/installation.md#opencode-v1)。

原生本地插件请按[源码教程](docs/source-install.zh-CN.md)（[English](docs/source-install.md)）或[离线包安装步骤](docs/installation.md#quick-install-from-an-offline-bundle)操作。

## 更新或卸载

在线 ChatGPT Desktop/Codex 安装使用以下命令：

| 操作 | 预览 | 执行 |
|---|---|---|
| 更新 CLI 和插件 | `ajr update --dry-run` | `ajr update` |
| 卸载 CLI 和插件 | `ajr uninstall --dry-run` | `ajr uninstall` |

完成后重启或重连宿主。卸载保留历史、日志及备份；有活动任务时拒绝卸载，除非显式使用 `--force` 先停止任务。这些维护命令需要 CLI 0.1.14 或更新版本；[旧版 CLI](docs/updating.md#update-the-terminal-command) 需先运行上方的 npm 安装命令。

按原安装方式维护：[在线及原生更新](docs/updating.md)、[OpenCode 更新](docs/updating.md#update-opencode-v1)、[卸载和配置移除](docs/uninstalling.md)。更新保留原数据目录；原生离线替换、Windows 包替换或不兼容 schema 迁移前，须先完成活动任务。兼容的 Linux runner 可在在线更新期间继续运行。若更新提示 schema 不兼容，[先等旧运行时的任务结束再重试](docs/updating.md#update-reports-an-unsupported-database-schema)，无需为此更新 Codex 应用。

## 日常使用

### 在 Agent 中使用

在宿主中选择已安装的 AgentJobRelay 插件。首次使用时，先让它调用 `job_doctor` 确认 MCP 连通，再直接描述任务：

> 后台执行这个项目的测试，完成后告诉我结果。

日常提示词无需程序路径或会话 ID。插件会绑定真实发起会话、提交任务并保存结果。ChatGPT Desktop 在已验证版本中可自动续接同一聊天；OpenCode V1 的续接仍属实验性支持。Codex CLI 使用收件箱，需要时再让 Agent 检查结果。

已发布的 0.1.19 运行时指引会为长任务规划有用的日志输出和少量中途汇报；明确要求“仅结束时通知”则保留完成时反馈。Goal 中间反馈仍须有实际用户授权。见[反馈规划与限制](docs/progress.md#choose-and-verify-feedback-before-yielding)；已安装宿主中的自主采用仍待验证。

运行时 0.1.23+ 会在冷却期间保留有界阶段／远端反馈，并显示待报阶段及 Goal 控制／投递诊断。Goal 汇报包含被合并的较早告警的有界上下文；结果不确定的宿主控制绝不重放。见[反馈限制](docs/progress.md#configure-repeated-feedback)和 [Goal 恢复](docs/goal-waiting.md#completion-and-recovery)；新增行为在 Windows 和已安装宿主中仍待验证。

Goal 恢复在交接中断后重连时返回原交接和下一步操作。已发布的 0.1.27 兼容 Desktop 返回的 `inputText` 活动信息，并在恢复 Goal 前检查发起轮次已结束。从 0.1.28 起，一次默认暂停批准可覆盖同一请求与 Goal 的后续后台轮次，无累计作业上限或审批期限。历史限额授权保留原范围。这些变更的已安装 Desktop 和真实模型验收仍待完成。见 [Goal 等待与恢复](docs/goal-waiting.md)及[实测记录](docs/live-e2e.md#user-reported-sustained-real-work-use)。

也可以提出：

> 打开 AgentJobRelay 的任务面板，让我查看正在运行的任务。

宿主支持时，插件会在聊天旁打开随包任务面板。MCP 提交和同聊天通知恢复见[使用指南](docs/usage.md)，持久规则与停止任务见[监控和 Web UI](docs/runtime-monitoring.md)。

### 命令行与 Web UI

安装 CLI 后，使用在线 ChatGPT/Codex 插件的数据目录打开面板或提交任务：

```bash
ajr ui
ajr start --timeout 60 -- cargo check
ajr list
ajr inspect <job-id>
```

当前源码构建的 Web UI 可在页头切换英文和简体中文。首次使用时按浏览器的语言偏好选择受支持的语言，默认回退到英文。

运行时 0.1.17+ 还支持 `start --title "运行项目测试" -- cargo test` 和 MCP `spec.title`。任务面板显示简短用途，详情保留完整命令；未命名的历史任务显示精简命令／项目提示。此功能需要更新运行时，已发布版本的支持情况见[实施状态](docs/IMPLEMENTATION_STATUS.md)。

已发布的 0.1.18 运行时新增任务级通知诊断与恢复指引、Agent 精简检查结果（`job_inspect`，或 `ajr inspect <job-id> --json --compact`）及有界近期日志轮转。使用 `ajr logs <job-id> --export <new-file>` 或任务面板可导出保留文本，缺失区间会明确标记；见[检查与日志](docs/runtime-monitoring.md)。

运行时 0.1.20+ 新增实际反馈状态卡片与可编辑的阶段／时长入口、具体的通知／Goal 恢复计划、全历史搜索（`ajr search --text "tests" --status failed`）及日志定位（`ajr search-logs <job-id> --stream stderr --text "error"`）。面板检索包含归档历史，日志保留原始字节上下文与缺口。磁盘策略默认低于 512 MiB 提醒、低于 64 MiB 拒绝新任务，保留活动任务及原键重试；使用 `ajr data policy --disk-warn-mib 1024 --disk-stop-new-jobs-mib 128` 预览调整。这些新增能力需要运行时 0.1.20 或更新版本；见[检查功能](docs/runtime-monitoring.md)和[容量策略](docs/data-maintenance.md#disk-pressure-and-backup-health-current-source)。

任务／告警页头在标题旁显示当前运行数和排队数，不再累计历史提醒。任务详情默认显示终端输出，可选择跟随新内容。进度、反馈、规则和事件放在独立标签中。当前源码的反馈页优先显示通知状态与适用的下一步，规则证据和投递历史可按需展开。展开执行信息可查看完整命令及原始 ID。

使用运行时 0.1.30 时，打开 **Codex 会话 → 延迟发送**，可在额度耗尽时选择工作目录和普通或 Goal 模式，预先提交 prompt 和图片。守护进程核实账户额度后发送到新聊天。已有会话可单独启用自动恢复，在原聊天中接续中断的任务。[Codex 会话管理](docs/codex-sessions.md)

运行时 0.1.21+ 会在列表、详情和全文搜索中展示提交的远程 launch 命令，区分本地观察目录与远端执行目录，并明确提示 attach 缺少命令元数据。此改动需要运行时 0.1.21 或更新版本，见[远程命令查看](docs/remote-execution.md#inspect-submitted-commands-0121)。

最后一条命令使用提交后返回的任务 ID；首次提交会自动启动 daemon。OpenCode 使用 `ajr opencode`，原生离线安装使用其记录的启动器及数据目录，具体见[命令参考](docs/commands.md)。

命令以当前用户的系统权限执行。任务完成、宿主接收（`accepted_by_host`）和实际观察到 Agent 继续执行是三项独立结果。卸载默认保留任务历史和日志，具体见[卸载指南](docs/uninstalling.md)及[故障排查](docs/troubleshooting.md)。

## 按需要查找文档

**[文档导航 / Documentation index](docs/README.md)** 按实际任务整理全部指南。

| 我想…… | 阅读 |
|---|---|
| 了解功能和宿主支持范围 | [功能说明](docs/features.md)、[当前限制](docs/limitations.md) |
| 安装或接入宿主 | [安装](docs/installation.md)、[Windows](docs/windows.md)、[宿主插件](docs/host-plugins.md) |
| 试用功能测试提示词 | [简体中文](docs/test-prompts.zh-CN.md) · [English](docs/test-prompts.md) |
| 执行任务或查找命令 | [使用指南](docs/usage.md)、[命令参考](docs/commands.md)、[监控](docs/runtime-monitoring.md) |
| 更新、卸载、备份或修复安装 | [更新](docs/updating.md)、[卸载](docs/uninstalling.md)、[数据维护](docs/data-maintenance.md)、[排障](docs/troubleshooting.md) |
| 查看进度和验证情况 | [实施状态](docs/IMPLEMENTATION_STATUS.md)、[实测记录](docs/live-e2e.md)、[路线图](docs/TODO.md)、[变更记录](CHANGELOG.md) |
| 参与开发或理解设计 | [贡献指南](CONTRIBUTING.md)、[测试](docs/testing.md)、[架构](docs/architecture.md)、[协议](docs/protocol.md)、[安全](docs/security.md) |
| 准备维护者发布或查找开发脚本 | [手动发布指南](docs/release.md)、[脚本索引](scripts/README.md) |

欢迎社区测试和 PR，尤其是 Claude Code 和更多宿主版本的验证。项目通过 npm 和自建 marketplace 分发，官方目录审批属于独立事项。采用 [MIT](LICENSE) 许可证。
