# Windows / Ubuntu 统一适配版

## current.10 图形界面更新（2026-12-13）

[下载 Windows 和 Ubuntu 预发布版](https://github.com/QShuiOwO/codex-migrate-current/releases/tag/v1.1.0-current.10)。Windows 提供单文件 EXE 和含命令行工具的 ZIP，Ubuntu 24.04 提供 x64 压缩包。

新版支持拖放备份、三步导入、对话搜索和归档筛选。筛选后的全选仅作用于匹配项。底部可核对筛选外的已选数量和备份所需的父对话。备份回滚改为逐条操作，删除前需单独勾选并确认。迁移引擎和备份格式沿用 current.9。

## current.9 兼容性更新（2026-12-12）

**本次更新使用了 GPT 6.3 Astra Max 辅助开发。** [下载 Windows 和 Ubuntu 预发布版](https://github.com/QShuiOwO/codex-migrate-current/releases/tag/v1.1.0-current.9)。

本机 Desktop 为 `26.1209.2770.0`，内置 `codex-cli 0.177.1`。已发布的 current.8 可以完成主要迁移操作。新增测试发现，改绑项目后，部分历史回合中的权限路径仍指向旧目录。current.9 将这两份工作区权限记录一起映射，保留子路径、特殊根、通配符及读写类型。原始对话正文保持不变。

如需修复已用 current.8 迁移的同一批记录，可使用原备份和相同的目录映射重新预览，核对冲突提示后再导入。补测中没有重复创建对话和项目。仅处理已声明工作区内的结构化路径，不根据这两份权限记录创建额外文件或受保护目录。验证范围见 [兼容性记录](docs/current-validation.md)。

以下是已发布版本的历史说明。

## current.8：2026-10-31 更新

当前源码版本为 `1.1.0-current.8`，修复含内联父历史的分叉会话导出时误报 `source contains duplicate thread IDs` 的问题。部分分叉 JSONL 的第一条 `session_meta` 标识子会话，后续还包含复制进来的父会话头；旧扫描器错误地反复覆盖会话 ID 和元数据，导致不同子会话被当成同一父会话并阻止导出。

扫描器现在仅用第一条会话头确定身份、工作目录、服务商和继承关系，继续读取后续历史消息。导出仍逐字节保留记录；真正重复的文件仍会被阻止导出。用户无需删除原始历史，升级后重新读取/刷新会话列表即可。

新增合成回归验证两个同父分叉可单独选择、导出、再导出，并在真实 Codex 中导入和恢复各自的完整历史。Windows 与 Ubuntu 共用此修复和统一打包流程。下载版本及使用说明见 [README](README.zh-CN.md)，本机验证见 [Ubuntu 验证记录](docs/ubuntu-validation.md)。

以下保留 current.7 及更早版本的历史说明。

## current.7：2026-10-30 更新

当前源码版本为 `1.1.0-current.7`。Windows x64 和 Ubuntu 24.04 x64 共用 `src/`、备份格式和版本号，分别构建 Windows ZIP 与 Ubuntu tar.gz。两个平台的 CI 均通过后方可进入统一发布流程；发布标签生成包含两端包及校验值的预发布草稿。

GUI 可选择 Desktop / CLI 导入目标。Ubuntu 默认 CLI：读取备份、选择本机工作文件夹并导入后，在该目录运行 `codex resume` 即可选择会话继续。Windows 默认 Desktop，保留项目注册流程；也可显式选择 CLI。命令行使用 `--target cli` 或 `--target desktop`。

CLI 模式恢复所选归档会话，映射工作区和权限路径，适配目标服务商，并通过原生接口校验目录/服务商筛选后的可见性。分叉祖先、旧历史、名称、重复导入及事务回滚继续保留。原始来源和服务商元数据用于往返比较；建议两台机器都使用 current.7。

Ubuntu 说明与本机验证见 [Ubuntu 使用指南](docs/ubuntu-cli.md)、[Ubuntu 验证记录](docs/ubuntu-validation.md)。Windows 的既有运行时验收记录见 [历史验证](docs/current-validation.md)；新增 Windows 构建结果以 current.7 CI 为准。发布流程见 [维护说明](docs/publishing.md)。

以下为 current.6 及更早版本的历史记录，其中的“当前/本次”指对应历史版本。

## current.6：2026-10-29 更新

当前源码和独立 EXE 为 `1.1.0-current.6`，下载见 [current.6 发行页](https://github.com/QShuiOwO/codex-migrate-current/releases/tag/v1.1.0-current.6)。current.5 在 Desktop `26.1023.6621.0` / `codex-cli 0.165.0-alpha.1.2` 下首次导入可通过，但重复导入会把 `\\?\D:\...` 与普通路径误判为不同目录并回滚。current.6 修复路径映射及数据库、rollout 校验中的等价路径处理，并保留不同目录的拒绝检查。

独立文件为 `Codex-Migrate-Current-1.1.0-current.6-Standalone-Windows-x64.exe`。53 项常规 Rust 测试、1 项 GUI 原生流程和 23 项原生迁移场景通过；普通、归档、仅历史记录的重复导入，以及分叉祖先、项目重绑定和回滚均通过。在此前 current.5 失败的同一隔离目标上直接重试成功，仍为 2 条对话、1 个项目，原生接口读回 2 轮、4 条消息。

验证使用本机 Windows、数据库 schema 62 和合成记录；没有迁移真实账号数据。UNC 路径格式有单元测试，未进行真实网络共享或 Linux 同等集成验收。下文保留已发布 current.5 及更早版本的历史说明。

2026-10-24 版本更新为 `1.1.0-current.5`，下载见 [GitHub Releases](https://github.com/QShuiOwO/codex-migrate-current/releases/tag/v1.1.0-current.5)。GUI 导出页现在自动读取本机活动与归档对话，默认不选择，支持单条、按项目和全部选择；导出前显示依赖父对话及实际导出总数。导出包仅包含所选对话、依赖父记录及其索引和元数据，导入时恢复名称与项目关系。CLI `export --thread UUID` 支持同样的选择性导出；不指定 `--thread` 仍执行完整目录备份。

单文件独立程序为 `Codex-Migrate-Current-1.1.0-current.5-Standalone-Windows-x64.exe`，许可说明已内置。验证使用 Desktop `26.1021.3705.0` / `codex-cli 0.164.0-alpha.11.1`，49 项常规 Rust 测试、1 项 GUI 原生流程和 20 项原生场景通过。current.5 的验证结果见独立程序旁的 VALIDATION.json。以下保留已发布版本的适配历史。

这是基于 [ChenglongLi777/codex-migrate](https://github.com/ChenglongLi777/codex-migrate) 的 [社区 Fork](https://github.com/QShuiOwO/codex-migrate-current)。基线为上游 `37f5300c15447921baf3b98d8ef09d07a3a60008`、v1.0.8；该次发布版本为 `1.1.0-current.5`，不是上游发布版，也不是 OpenAI 官方工具。

2026-10-08 的适配目标是这台 Windows 电脑的 ChatGPT Desktop `OpenAI.Codex 26.1002.7124.0`，对应原生运行时 `codex-cli 0.162.0-alpha.2`。测试使用独立目录中的合成对话，没有迁移或改写真实 `.codex`。

## 可执行程序

Windows x64 发布包从本 Fork 的 Releases 下载，解压后的程序为：

- `codex-migrate.exe`：命令行程序。
- `codex-migrate-gui.exe`：图形界面，沿用原项目的操作流程，迁移引擎已更新。

程序可以自动寻找 `%LOCALAPPDATA%\OpenAI\Codex\bin\*\codex.exe`；也可以显式设置 `CODEX_MIGRATE_CODEX_BIN`。分页历史需要使用与桌面应用匹配的原生运行时。

## current.5 自动创建额外目录

导入页为额外目录自动填写可在本机使用的原始绝对路径。不存在的目录标记为“导入时自动创建”，不再要求先手动创建。预览不写入文件系统；正式导入创建所需目录并记录到回滚快照。目录创建失败会输出路径和系统错误；回滚仅移除本次创建且仍为空的目录，不会删除已有目录或用户文件。跨系统路径、同名文件、无权访问的目录仍需选择可用位置。此操作只创建空目录，不复制原项目文件。

## current.3 额外目录待处理检查

2026-10-10 修复：主项目已映射但额外的 `visualizations` 目录未映射时，GUI 曾显示“0 个路径待处理”，用户点击预览后才得到缺失目录错误。现在计数覆盖已选会话需要的额外目录，预览按钮在补齐映射前禁用，并在项目卡片显示明确提示。只属于未选会话的目录不计入当前任务，“仅恢复历史”继续忽略项目绑定。

已有 current.2 可以直接解决该预览错误：为显示“尚未映射”的额外目录点击“使用项目目录”，或先创建目标目录再通过该行“选择文件夹”指定它。映射只修改记录中的路径，不会复制该目录内的文件。此次日志中的原生运行时版本匹配，失败停在预览阶段，没有执行对话数据导入。

## current.2 导入修复与失败日志

2026-10-09 修复 GUI 只显示“failed / 已回滚”的问题。现在保留完整错误链，失败自动展开日志，可复制或另存。预览和导入会自动生成独立日志，Windows 默认目录为 `%LOCALAPPDATA%\codex-migrate\logs\`，错误中会显示确切文件位置；`CODEX_MIGRATE_LOG_DIR` 可指定其他日志目录。日志在目标对话目录之外，回滚不会删除它。

绑定项目时，GUI 列出记录中额外的工作目录和权限目录。为每项选择本机文件夹；确实希望合并到主项目目录时可点击“使用项目目录”。主项目的子目录沿用主项目映射，不需要逐项选择。仅恢复历史仍使用占位目录。缺失映射现在会在预览/写入前报错。

Windows 自动发现优先使用 Desktop 自带运行时，再查 PATH；显式的 `CODEX_MIGRATE_CODEX_BIN` 仍具有最高优先级。日志记录程序/运行时版本、运行时位置、数据根、映射、事务、失败步骤、完整错误及原生进程 stderr 尾部。它不主动收集对话正文或凭据，凭据字段相关诊断行会被遮蔽；分享日志前核对其中的本机路径和线程 ID。

目标机器此次失败尚未获得底层日志，不能仅凭版本号确认唯一原因。复测覆盖合成备份经过 GUI 选项构建和真实运行时导入，不等同于真实账号的完整鼠标点击验收。

## 本次修改

| 原有问题 | 现在的处理 |
|---|---|
| 新版 `history_mode=paginated` 和 `item_completed` 元数据未识别 | 识别分页历史、用户消息、结构化 `source` 和新版线程元数据；保留分页模式与原生名称 |
| 只选择分叉子对话可能漏掉父记录 | 自动包含 `history_base` 的祖先，按父记录在前的顺序导入；缺失或循环依赖直接失败 |
| 映射 cwd 后父记录字节长度变化 | 按父记录的新内容重算 `end_byte_offset`，保留独占 ordinal 截止位置 |
| 原生注册失败后直接写数据库会制造“成功”假象 | 对分页历史和新版项目数据库要求原生注册成功；遍历全部历史页并核对已完成消息 ID，失败自动回滚 |
| 新版项目列表来自数据库/API | 使用 `project/import` 和 `thread/metadata/update` 重建项目、多根目录和线程归属；重复导入复用项目 |
| 仅修改 cwd，其他工作区根仍是旧路径 | 映射 `runtime_workspace_roots`、`workspace_roots`、权限中的明确目录字段；额外根未映射则报错 |
| 历史显示缓存与改写后的 JSONL 不一致 | 只失效相关线程及其后代的显示投影，由运行时重建；保留实时历史表 |
| 已归档记录无法直接 resume | 临时通过原生接口解除归档，完成注册/校验后恢复归档 |
| 只备份状态库，回滚不完整 | 对数据根、SQLite 根和 `sqlite/` 中现有 `.sqlite`/`.db` 使用在线备份；跟踪新增数据库、原生移动的 rollout、索引和旧版项目 JSON |
| 新版本缺少 session_index 行被误判损坏 | 分页/内部对话不强制要求每条都存在于旧索引；迁移仍维护兼容索引 |
| HTML 导出遗漏仅存在于显示事件中的消息与分叉祖先 | 解析新版用户/助手完成事件，并按 `history_base` 合并父历史 |

原有 legacy 格式仍可使用；只有旧 schema、旧历史在无法使用运行时时才保留 SQLite 后备模式。当前格式不会静默降级。

## 使用方法

执行实际迁移或回滚前，完全退出 ChatGPT Desktop 和所有 Codex CLI 会话。当前工具会识别 `ChatGPT.exe` 和 `Codex.exe`。备份源目录后，先查看 dry-run 结果；自动补齐的父对话也会出现在预览中。

```powershell
# 若自动发现的运行时不正确，指定与桌面应用一致的 codex.exe。
$env:CODEX_MIGRATE_CODEX_BIN = 'C:\实际安装路径\codex.exe'

# 扫描备份（不会实际导入）
.\codex-migrate.exe scan 'D:\Backup\Codex_backup'

# 查看迁移计划，OLD=NEW 必须是对应的绝对目录。
.\codex-migrate.exe import 'D:\Backup\Codex_backup' `
  --thread '实际对话UUID' --map 'C:\旧项目=D:\新项目' --dry-run

# 审阅计划后，去掉 --dry-run 执行迁移。
# 迁移输出的 transaction id 可用于回滚。
.\codex-migrate.exe rollback '实际TRANSACTION_ID'
```

同一项目有多个工作区根时，给每个旧根提供 `--map`。只需保留历史时使用 `--history-only '旧cwd'`，工具将创建迁移历史目录，且不把它注册成实际项目。

`--codex-home` 指定 JSONL 和配置所在目录；`CODEX_SQLITE_HOME` 指定数据库目录，未设置时随目标 home。若环境中已有这个变量，指定自定义 home 时也必须核对它，避免把测试导入数据库指向正式数据根。

```powershell
# 指定完全隔离的目标，适合先试迁移。
$env:CODEX_SQLITE_HOME = 'D:\MigrationPreview'
.\codex-migrate.exe import 'D:\Backup\Codex_backup' `
  --codex-home 'D:\MigrationPreview' --thread '实际对话UUID' `
  --map 'C:\旧项目=D:\新项目' --dry-run
```

实际需要正式数据根时，应恢复正确的 `CODEX_SQLITE_HOME` 或删除这个临时环境变量。GUI 也遵循这两个数据根设置。

## 验证与构建

回归与运行时集成测试结果记录在 `docs/current-validation.md`。集成测试脚本会在 `test-results/` 下新建目录，从头生成合成记录，只调用历史/项目 API，不调用 `turn/start` 或模型推理。

```powershell
.\scripts\build-current.ps1 -Mode Test -Gui
.\scripts\build-current.ps1 -Mode Release -Gui
python .\tests\current_runtime.py --codex-bin 'C:\实际安装路径\codex.exe' `
  --migrate-bin "$PWD\target\release\codex-migrate.exe"
```

没有工作区便携工具链时，脚本使用系统 Cargo。也可直接运行 `cargo test --features gui` 和 `cargo build --release --features gui`。

## 已知范围

- 适配的是 ChatGPT Desktop 中本地 Codex 代码对话的 `.codex` 存储。Chat/Work 云端账号历史及 `codex-dev.db` 云端目录不能靠导入本地 rollout 迁移，本副本没有实现此类账号迁移。
- 迁移对话历史和项目关系，不自动复制项目源码、附件实体或 generated artifacts，也没有搬运 `thread_attachments` 等关联数据。含附件的备份需要另外保留这些实体与路径；本文不将附件完整性列为通过项目。
- 验证覆盖本机 Windows 版本与原生协议。GUI 已构建和运行逻辑测试；未通过实际桌面界面完成一次正式账号导入。macOS/Linux、其他版本和组织策略配置未做同等集成验证。
- 权限只映射已识别的结构化路径，不改写对话正文中的历史命令、系统说明和路径文本。恢复执行新任务时仍需按新设备环境审核工作区与权限。
- 回滚恢复迁移时的数据库和文件快照。迁移之后新增的对话或修改也可能被旧快照覆盖；应在后续继续聊天前完成验收，需要回滚时先备份当前数据。空的测试/历史目录可能保留。
- App Server 的项目与分页接口仍可能随版本变化；不保证未来版本永久兼容。新接口不匹配时应失败并回滚，而不是静默写入旧索引。

本 Fork 的中英文入口说明见 `README.md` 和 `README.zh-CN.md`。原许可和署名文件均保留，上游原始说明仍可从基线提交查看。

2026-10-10 GUI 原生复测使用本机更新后的 Desktop `26.1007.2314.0` / `codex-cli 0.162.0-alpha.17.2`，额外目录分别映射和“使用项目目录”后的合成导入均通过。`26.1002.7124.0` / `0.162.0-alpha.2` 的 16 项完整引擎验证保留在 current.2 记录中。本次 GUI 修复未改动迁移引擎。
