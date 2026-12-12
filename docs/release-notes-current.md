## Codex Migrate Current 1.1.0-current.10

本次预发布重新设计了图形界面，沿用 current.9 的迁移引擎和备份格式。已有备份可以继续使用。

### 下载

- **Windows x64 单文件版**可[直接下载 EXE](https://github.com/QShuiOwO/codex-migrate-current/releases/download/v1.1.0-current.10/Codex-Migrate-Current-1.1.0-current.10-Standalone-Windows-x64.exe)，无需解压或额外安装 VC++ 运行库。导入对话时，目标电脑仍需安装兼容的 ChatGPT Desktop 或 Codex CLI。
- [Windows x64 完整版 ZIP](https://github.com/QShuiOwO/codex-migrate-current/releases/download/v1.1.0-current.10/Codex-Migrate-Current-1.1.0-current.10-Windows-x64.zip) 包含 GUI 和 CLI，需安装 VC++ v14 x64 运行库。
- [Ubuntu 24.04 x64 完整版](https://github.com/QShuiOwO/codex-migrate-current/releases/download/v1.1.0-current.10/Codex-Migrate-Current-1.1.0-current.10-Ubuntu-24.04-x64.tar.gz) 包含 GUI 和 CLI，解压后运行 `./codex-migrate-gui`。

每个下载文件均附带 SHA-256 校验文件。单文件版另附构建信息和验证记录。

### 操作变化

- **三步导入**。拖入备份文件夹或输入路径，选择 ChatGPT Desktop 或 Codex CLI。勾选对话并映射项目目录后，预览新增、更新和保留本机内容的数量。
- **搜索与筛选**。支持按对话标题、项目路径或 ID 搜索。全选结果只影响匹配项，底部会显示筛选外的已选数量。导出分叉对话时可展开查看附带的完整父对话。
- **回滚与删除分开**。每条备份都有单独的回滚按钮。批量删除需主动勾选并确认，刷新后清空删除选择。

[查看导入界面](https://github.com/QShuiOwO/codex-migrate-current/blob/v1.1.0-current.10/docs/screenshots/current10-import.png) · [查看导出界面](https://github.com/QShuiOwO/codex-migrate-current/blob/v1.1.0-current.10/docs/screenshots/current10-export.png)

### 验证范围

Windows 上使用 Desktop `26.1209.2770.0` 的 `codex-cli 0.177.1`。67 项常规测试包含 6 项新增 GUI 交互测试。另通过了 23 项 Desktop 场景、9 项 CLI 场景和 GUI 原生导出、预览、导入流程。验证使用隔离的合成数据，未在真实账号中执行迁移。详见[验证记录](https://github.com/QShuiOwO/codex-migrate-current/blob/v1.1.0-current.10/docs/current-validation.md)。

本工具处理本地 Codex 对话。项目文件和附件实体需要另行复制，普通 ChatGPT 云端聊天记录不在迁移范围内。

本版保留了 **GPT 6.3 Astra Max** 辅助完成的 current.9 历史权限路径修复。上游 MIT 许可和原作者署名均保留。
