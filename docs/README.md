# Documentation / 文档导航

[English Home](../README.md) · [中文首页](../README.zh-CN.md)

Quick links: **[Install / 安装](installation.md)** · **[Usage / 使用](usage.md)** · **[Update / 更新](updating.md)** · **[Uninstall / 卸载](uninstalling.md)**

Choose a guide by task below. Version-specific verification records and the project backlog live under [Status and evidence](#status-and-evidence--进度与验证).

## Install & connect / 安装与接入

| Task / 任务 | Guide / 文档 |
|---|---|
| Install published CLI or ChatGPT Desktop / Codex plugins / 安装已发布版本 | [Installation](installation.md) |
| Build and install a local plugin from source / 从源码安装本地插件 | [Source install](source-install.md) · [中文教程](source-install.zh-CN.md) |
| Windows setup, automatic daemon startup, and binding permissions / Windows 安装与权限 | [Windows guide](windows.md) |
| Cross-build the experimental macOS ARM64 runtime / 交叉构建实验性 macOS ARM64 运行时 | [macOS ARM64 development](macos-arm64.md) |
| Develop or verify Claude Code adapters / 接入与验证其他宿主 | [Host plugins](host-plugins.md) |

## Capabilities & boundaries / 功能与边界

| Question / 需要了解 | Guide / 文档 |
|---|---|
| What can AgentJobRelay do and which hosts are supported? / 有哪些功能与宿主支持？ | [Features & support](features.md) |
| What is unsupported or still needs qualification? / 当前有哪些限制？ | [Current limitations](limitations.md) |
| What permissions, data ownership, and trust boundaries apply? / 权限与安全边界？ | [Security & data ownership](security.md) |

## Everyday operation / 日常使用

| Task / 任务 | Guide / 文档 |
|---|---|
| Choose the agent workflow and review jobs by chat / 选择 Agent 工作流并按会话查看任务 | [Agent quick start](usage.md#agent-quick-start) · [Group controls](runtime-monitoring.md#review-and-stop-several-tasks) |
| Submit jobs, batches, and queues; inspect results; recover notifications / 提交任务、批量排队与恢复通知 | [Usage walkthrough](usage.md) |
| Delegate to local AI tools / 委托给本地 AI 工具 | [Agent delegation](ai-delegation.md) |
| Pause an active Desktop Goal while background jobs run / 后台任务期间暂停 Goal | [Goal waiting](goal-waiting.md) |
| Check Codex and Antigravity quota and set weekly reminders / 额度管理和周重置提醒 | [Quota](usage.md#weekly-quota-reminders) |
| Auto-resume quota-limited chats or queue new text/image prompts / 恢复原会话或预排图文消息 | [Codex sessions](codex-sessions.md) (experimental) |
| Turn Codex chat summaries into suggested edits to docs and skills / 从 Codex 会话摘要生成文档与技能改进建议 | [Doc and skill improvements](insights.md) · [文档与技能改进](insights.zh-CN.md) |
| Launch/attach remote commands or observe GitHub Actions attempts / 远程任务与 CI 观察 | [Remote execution](remote-execution.md) |
| Inspect/watch jobs, manage monitor rules, search logs, or use Web UI / 监控、搜索与 Web UI | [Monitoring & Web UI](runtime-monitoring.md) |
| Emit structured progress and configure repeated mid-run alerts / 阶段与指标中途反馈 | [Mid-run feedback](progress.md) |
| Look up CLI commands, profiles, and MCP tools / 查询命令、数据目录与 MCP 工具 | [Command reference](commands.md) |
| Copy ready-to-use test prompts / 复制功能测试提示词 | [English](test-prompts.md) · [简体中文](test-prompts.zh-CN.md) |

## Maintenance & troubleshooting / 维护与排障

| Task / 任务 | Guide / 文档 |
|---|---|
| Update online or native installations / 更新已发布包或原生本地安装 | [Updating & repair](updating.md) |
| Refresh a known native cache or repair an interrupted replacement / 缓存刷新与中断修复 | [Cache refresh](updating.md#cache-inspection-and-refresh) · [Repair](updating.md#compatibility-and-interrupted-operations) |
| Remove CLI, plugin, or standalone MCP configuration / 卸载与移除配置 | [Uninstalling](uninstalling.md) |
| Understand archival, disk policy, backups, and restore / 归档、容量、备份与恢复 | [Data maintenance](data-maintenance.md) |
| Diagnose missing tools, old daemons, startup, or delivery failures / 故障排查 | [Troubleshooting](troubleshooting.md) |

## Status and evidence / 进度与验证

| Question / 需要了解 | Authoritative document / 对应文档 |
|---|---|
| What is implemented and tested right now? / 当前实现与测试情况？ | [Implementation status](IMPLEMENTATION_STATUS.md) |
| What has been verified in real hosts and browsers? / 真实宿主与浏览器验证？ | [Live verification](live-e2e.md) |
| What work remains, is deferred, or was cancelled? / 待办、暂缓与取消事项？ | [TODO / Roadmap](TODO.md) |
| What changed in each version? / 各版本变更记录？ | [Changelog](../CHANGELOG.md) |

Installation success, tool discovery, host acceptance (`accepted_by_host`), and observed Agent continuation are tracked separately. Status documents hold only the latest applicable evidence; older runs stay in Git history.

## Development & releases / 开发与发布

| Task / 任务 | Guide / 文档 |
|---|---|
| Contribute a change or report host verification / 参与贡献 | [Contributing](../CONTRIBUTING.md) · [Development contract](../AGENTS.md) |
| Run automated checks and browser checks / 自动化测试 | [Testing](testing.md) |
| Review GitHub Actions CI checks and branch protection / GitHub Actions CI | [CI guide](ci.md) |
| Run a manual installation and ChatGPT Desktop acceptance check / 人工验收 | [Manual acceptance](manual-testing.md) |
| Understand module ownership and runtime boundaries / 架构与源码映射 | [Architecture](architecture.md) |
| Inspect IPC, MCP, progress, and delivery protocols / 协议与兼容性 | [Protocol reference](protocol.md) |
| Read project scope or architecture decision records / 规范与设计决策 | [Project spec](../PROJECT_SPEC.md) · [ADRs](adr/) |
| Edit and export project icons / 图标维护 | [Icon guide](../assets/icons/README.md) |
| Prepare, publish, or verify a release / 维护者发布与核验 | [Release guide](release.md) · [Script index](../scripts/README.md) |

Package-specific notes: [npm runtime](../packages/runtime/README.md), [ChatGPT Desktop / Codex](../plugins/chatgpt/README.md).
