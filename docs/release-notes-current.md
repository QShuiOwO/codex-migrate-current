## Codex Migrate Current 1.1.0-current.9

> **本次更新使用了 GPT 6.3 Astra Max 辅助开发。** 它参与了 Desktop 兼容性检查、历史权限路径修复、代码整理和回归测试。

从旧电脑迁移对话并更换项目目录后，current.8 可能已更新工作目录，但部分历史回合的权限记录仍指向原位置。current.9 会同步更新这些记录，保留受限制的子路径、读写类型和通配符。对话正文中的旧路径保持原样。

已使用 current.8 导入的用户，可用原备份和相同的目录映射重新预览。确认没有内容冲突后再导入。升级测试中，旧路径已修正，对话和项目均未重复创建。

本版还合并了首次导入与重复导入的处理逻辑，减少了扫描记录时的重复解析和数据库查询。

### 下载

- Windows x64 的 `Codex-Migrate-Current-1.1.0-current.9-Windows-x64.zip` 包含 GUI 和 CLI，需要 VC++ v14 x64 运行库。
- Ubuntu 24.04 x64 的 `Codex-Migrate-Current-1.1.0-current.9-Ubuntu-24.04-x64.tar.gz` 包含 GUI 和 CLI，解压后运行 `./codex-migrate-gui`。
- 两个压缩包均附带 SHA-256 校验文件，内含 MIT 许可证、上游署名和第三方许可。

### 验证范围

Windows 本机使用 Desktop `26.1209.2770.0` 与 `codex-cli 0.177.1`。61 项常规 Rust 测试、23 项 Desktop 迁移场景、9 项 CLI 场景及 GUI 原生流程通过，另验证了分叉、附属对话和从 current.8 重试导入。测试使用隔离合成数据，未在真实账号中操作对话。详见 [完整验证记录](https://github.com/QShuiOwO/codex-migrate-current/blob/v1.1.0-current.9/docs/current-validation.md)。

本次为预发布版。工具处理本地 Codex 代码对话，项目文件和附件实体需另行复制。普通 ChatGPT 云端聊天记录不在迁移范围内。
