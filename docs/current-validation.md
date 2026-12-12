# 当前版本验证记录

## 2026-12-13 current.10 图形界面与迁移验证

Windows x64 上使用 Desktop 26.1209.2770.0 的原生运行时 `codex-cli 0.177.1` 和隔离的合成数据。共通过 67 项常规 Rust 测试，另通过 1 项 GUI 原生导出、预览和导入测试、23 项 Desktop 场景及 9 项 CLI 场景。还复测了从 current.8 重试导入的目录映射。详见 [Windows 测试摘要](current-runtime-results.json)。

- 新增的 6 项交互测试覆盖文件夹拖放、搜索、筛选后全选、切换目录与回滚备份选择、历史模式和分叉父对话提示。测试在 900 × 600 的虚拟窗口中发送输入事件，包含英文布局检查。
- 使用示例项目查看了中英文界面在 900 × 600 和 1160 × 760 窗口下的布局。单文件版在仅包含 EXE 的目录中启动、响应并正常退出。
- 本次未在真实账号中导入数据。截图中的项目和对话为示例。发布版单文件程序的构建提交及校验值以 Release 附件为准。

## 2026-12-12 current.9 Windows Desktop 兼容性复核

本机 Desktop 为 `26.1209.2770.0`，正在运行的原生程序为 `codex-cli 0.177.1`。Windows 另有 `OpenAI.CodexPrimaryRuntime 26.1210.742.0` 软件包。本次以正在运行的 codex.exe 及实际自动发现结果为准。

| 检查项 | GitHub current.8 | current.9 Windows 本地构建 |
| --- | --- | --- |
| 程序来源 | 校验通过的 Windows x64 MSVC ZIP，提交 `a570ce7` | 基于同一提交修改，Rust 1.99.0 GNU 独立构建 |
| Desktop 原生迁移 | 23/23 | 23/23 |
| Windows 上的 CLI 模式与往返导入 | 9/9 | 9/9 |
| 内联分叉、附属对话 | 父子关系和原生消息读回通过 | 同样通过 |
| 工作区权限路径 | 迁移成功后两处历史路径仍指向旧目录 | 新导入和旧版目标重试均通过 |
| 自动发现与合成目标诊断 | 0.177.1，完整性正常 | 0.177.1，完整性正常 |

与 2026-11-13 相比，状态库从 schema 62 升至 64，新增 `session_model_ids` 和列表索引。历史库从 schema 8 升至 10，增加实时观察索引及 `thread_turns.client_turn_id`。补测核对了合成回合 ID 在 JSONL 与原生历史库中的一致性。检查时本机没有非空的 `session_model_ids` 样本，未验证这张表内容的跨机器保留。

主要场景覆盖选择性导出、活动和归档记录、仅恢复历史、分叉祖先、项目名称及多根目录、205 条消息分页、重复导入、工作区重绑定、自动建目录、失败日志、自动与手动回滚、独立 SQLite 存储位置及服务商切换。附属对话按迁移前后原生接口返回的回合、消息 ID 和数据库父关系核对。CLI 测试原先直接比较 Windows 路径字符串，已改用 `os.path.samefile` 检查目录身份，两版均按这一标准复测。

新测试 `tests/desktop_metadata.py` 使用合成工作区和权限记录。current.8 会更新 cwd，但 `permission_profile.file_system` 与 `file_system_sandbox_policy` 的历史路径保留原值。current.9 根据已声明的工作区映射这些路径，保留特殊根、读写类型、受保护子路径和通配符。用 current.8 先导入，再用相同备份和映射在 current.9 重试，项目和对话均未重复。该检查反映历史记录中的路径一致性，未评估未来执行任务时的操作系统权限。

本地开发版通过格式检查、Clippy、61 项常规 Rust 测试和 1 项 GUI 原生流程。GUI 流程验证了选择性导出、预览、自动创建目录及导入。系统执行策略拦截了单独启动 GUI 窗口的检查，本次未做窗口或鼠标操作验收。所有导入、回滚和原生读回均使用独立合成数据，本机实际存储仅做只读结构检查。未向模型发送请求，未测试真实账号完整迁移、Ubuntu 实机、云端对话或附件实体复制。两端的发行包由 GitHub Actions 另行构建和校验。

以下命令可在项目目录复测新版权限记录。将程序参数换为实际路径。省略 `--previous-bin` 可单独测试全新导入。

```powershell
python -B tests/desktop_metadata.py --codex-bin 'C:\path\codex.exe' --migrate-bin 'target\release\codex-migrate.exe' --previous-bin 'C:\current.8\codex-migrate.exe'
```

以下保留历次验证记录，其中引用的历史结果以对应版本为准。

## 2026-10-29 current.6 Windows 路径兼容修复

本机更新为 Desktop `26.1023.6621.0` / `codex-cli 0.165.0-alpha.1.2`，state schema 62。current.5 的完整套件在第 5 项重复导入时失败；普通、归档、仅历史记录均能复现，回滚前后合成数据库和文件一致。

current.6 将实际路径的规范形式用于校验，对跨设备映射中的扩展盘符/UNC 路径做等价处理，保留盘符根及目录边界。新增测试同时验证等价路径可接受、不同目录仍拒绝、Unix 路径仍区分大小写。格式、Clippy、53 项常规 Rust 测试通过；当前运行时下 23 项原生场景和 1 项 GUI 原生流程通过。此前失败的同一合成目标直接重试成功，对话/项目未重复且分叉消息完整。

此处原生集成结果来自本地 GNU 构建；当前 JSON 汇总已更新为 current.6。GitHub CI 另检查并打包 MSVC ZIP，最终构建和文件校验信息随 Release 提供。没有操作真实账号对话，也未对真实 UNC 共享、Linux 或 GitHub MSVC 包做本次同等验证。

## 2026-10-24 current.5 选择性导出、自动创建目录与独立 EXE

测试环境为 Windows x64、Desktop `26.1021.3705.0` / `codex-cli 0.164.0-alpha.11.1`。Rust 1.99.0 GNU / LLVM-MinGW MSVCRT 构建通过格式检查、Clippy、49 项常规 Rust 测试；另通过 1 项合成 GUI 导出—预览—导入流程和 20 项原生迁移场景。最新场景汇总见 [current-runtime-results.json](current-runtime-results.json)，不包含本机输出路径。

新增验证覆盖只导出所选对话及其分叉祖先、保留归档/名称/多根项目关系、预览不创建额外目录、正式导入创建目录、运行时失败后回滚新建空目录、同名文件不覆盖，以及未选目录不创建。手动回滚保留已有目录和后来写入的用户文件。

独立 EXE 在只有一个 EXE 的隔离目录、仅含 Windows 的 PATH 下启动成功；直接 DLL 导入仅包含系统组件，不要求额外 VC++ 运行库或同目录 CLI。完整 MIT 署名和第三方许可内置。此为本机合成测试与启动验证，未执行真实账号完整鼠标导入、干净 Windows 虚拟机或 Linux 等价验收。独立程序的 BUILD-INFO.json 和 VALIDATION.json 随 Release 提供；GitHub CI 另检查并打包 MSVC ZIP。

## 2026-10-10 current.3 GUI 待处理检查

日志显示 current.2 正确拒绝了未映射的额外 `visualizations` 目录，运行时版本匹配，操作停在预览阶段。GUI 同时显示“0 个路径待处理”，是待处理统计未包含额外目录造成的误导。

current.3 修改 GUI 的待处理计数、预览入口和提示，迁移引擎不变。常规 Rust 测试 41 项通过，新增两项验证主项目已映射但额外目录未映射的计数，以及未选会话/仅历史模式不计入当前任务。单独启用的合成 GUI 原生流程增加“使用项目目录”路径合并情况，验证映射后能导入。未将用户提供的原始日志、截图、线程 ID 或项目名写入仓库。

下面保留此前引擎与发布包的验证记录；当时的 current-runtime-results.json 记录 current.2 的 16 项结果；当前文件已更新为 current.5。current.3 最终 MSVC 包的复核见 Release 说明。

## 2026-10-09 current.2 导入修复

目标仍为 Desktop `26.1002.7124.0` / `codex-cli 0.162.0-alpha.2`。39 项常规 Rust 测试通过（新增完整错误链、持久日志/日志写入失败、运行时退出 stderr、GUI 额外目录映射及 glob 限制保留测试）。另单独启用一项 GUI 原生集成测试：合成记录经过导出备份、GUI 项目和选项构建、缺失额外映射的预览拒绝、补齐映射后原生导入和数据校验，全部通过。该测试默认忽略，需显式提供原生运行时。

新版 release CLI 通过 16 项合成原生场景；在之前 13 项场景上新增：缺少额外目录在预览前拒绝并保留日志、投影失败保留底层原因与回滚结果、错误运行时退出时保留初始化 stderr 并恢复目标。汇总见 [current-runtime-results.json](current-runtime-results.json)。这里的构建目标标明在 JSON 中；MSVC 发布包将在发布前下载复核，最终二进制结果见 Release 说明。

失败日志位于目标历史目录之外；记录程序/运行时版本、路径、映射、事务 ID、进度和完整错误链。成功 RPC 内容不写入日志；凭据字段相关诊断行被遮蔽，源对话没有改写。没有在目标机器或真实账号中复现用户此次具体失败，也没有执行完整鼠标点击验收。

显式运行 GUI 原生流程：

```powershell
$env:CODEX_MIGRATE_CODEX_BIN = 'C:\实际运行时\codex.exe'
# 先删除测试 shell 中可能遗留的 CODEX_SQLITE_HOME，避免指向正式数据根。
cargo test --features gui --bin codex-migrate-gui gui_export_preview_and_import_with_native_runtime -- --ignored --nocapture
```

以下保留 current.1 的原始验证记录。

日期：2026-10-08。副本版本：`1.1.0-current.1`。

本机目标：Windows x64，ChatGPT Desktop MSIX `OpenAI.Codex 26.1002.7124.0`，实际原生运行时 `codex-cli 0.162.0-alpha.2`。

构建工具：Rust `1.99.0`（GNU），LLVM-MinGW `20261006`（MSVCRT），依赖由现有 Cargo.lock 解析。便携工具链放在工作区 `.toolchain/`，没有更改系统 PATH。

## 源码回归

`cargo test --features gui`：**33 项通过，0 失败**。

- 核心单元测试 23 项，包括旧格式、路径映射、父历史排序、缺失/循环依赖、分页根目录、管理式权限路径与分叉字节边界。
- GUI 逻辑测试 4 项。
- CLI 回归 6 项，验证旧 SQLite 后备模式、扫描、导出、重复导入修复与回滚。

`cargo clippy --all-targets --features gui`：通过，无警告。

`cargo fmt --all -- --check`：通过。

`cargo build --release --features gui`：CLI 和 GUI 的 Windows x64 发布程序构建成功。

## 当前原生运行时集成

脚本：[tests/current_runtime.py](../tests/current_runtime.py)。结果：[current-runtime-results.json](current-runtime-results.json)。**13 项通过，0 失败**，覆盖：

1. dry-run 不写入目标，自动展开并排序分叉父历史。
2. 全新目标数据根初始化；分页分叉、已归档父对话、Unicode 名称、多根项目；源对话与源业务数据库未改变。
3. 分页分叉 HTML 同时包含父记录和子记录的消息。
4. 重复导入、备份目录改名后再次导入不产生重复对话历史或项目。
5. 已缓存的分页分叉重新绑定路径；手动回滚后状态库、显示历史、rollout 和兼容索引与操作前一致。
6. 205 条消息跨越三页读取，验证没有仅读取第一页；无源数据库的 JSONL 备份重复导入仍复用项目。
7. 父历史缺失在写入前被拒绝。
8. 合法记录已经导入后，遇到运行时不支持的消息类型导致失败，自动回滚恢复原有业务数据。
9. legacy 对话使用当前运行时后保持 legacy 模式。
10. 缺少原生运行时的分页迁移在写入前被拒绝。
11. 已归档分页对话迁移后仍归档，历史可读取。
12. 仅历史模式为分叉建立占位工作区，不创建实际项目。
13. 单独的 `CODEX_SQLITE_HOME` 正确接收数据库；回滚全新目标删除新增状态库与显示历史库。

这些场景运行在 `test-results/` 内的合成数据根；没有读取正式配置、凭据或真实对话，没有调用 `turn/start`，没有发起模型推理。集成脚本的对比关注业务数据库与文件内容，不要求 SQLite 文件的物理字节布局一致。

## 2026-10-09 发布包复核

[GitHub Actions CI](https://github.com/QShuiOwO/codex-migrate-current/actions/runs/37923815341) 使用 Rust 1.99.0、`x86_64-pc-windows-msvc` 完成格式检查、Clippy、33 项测试、GUI/CLI release 构建、230 个已解析依赖的许可收集及打包，全部通过。

下载该构建产物后，核对 ZIP 和两个程序的 SHA-256、原 MIT 许可、依赖/字体许可、Rust 工具链版权文档以及构建提交信息。使用包内 MSVC CLI 再次运行上述 **13 项原生运行时场景，全部通过**；最新汇总记录在 `current-runtime-results.json`，已移除本机输出目录。GUI 在隔离的 `CODEX_HOME` / `CODEX_SQLITE_HOME` 下启动后保持运行，随后关闭测试进程；没有执行完整 GUI 导入。

MSVC 发布程序导入 `VCRUNTIME140.dll`，运行要求为 Microsoft Visual C++ v14 x64 Redistributable；README 给出微软官方下载说明。正式对话、账号配置和凭据仍未参与测试。

## 验证边界

本记录证明本机版本的原生历史/项目接口与迁移逻辑可以配合工作。没有在真实账号中实际导入，也没有对 GUI 做完整点击验收；没有跨平台集成结果。云端 Chat/Work 历史、附件实体与其他生成物不在本次迁移实现和验证范围。完整说明见 [CURRENT-VERSION.md](../CURRENT-VERSION.md)。

2026-10-10 GUI 原生复测使用本机更新后的 Desktop `26.1007.2314.0` / `codex-cli 0.162.0-alpha.17.2`，额外目录分别映射和“使用项目目录”后的合成导入均通过。`26.1002.7124.0` / `0.162.0-alpha.2` 的 16 项完整引擎验证保留在 current.2 记录中。本次 GUI 修复未改动迁移引擎。
