# Logseq First 开发交接

用户希望由 Claude Code 接手后续开发。使用中文沟通。先看用户本轮要求，再读 README.md 和当前工作树。以下进度为交接时的快照，后续修改以实际代码为准。

## 先保护现有工作

交接时 HEAD 为 `7ac9c92`，本地包含大量尚未提交的实现，包括新文件。运行 `git status --short -uall` 和 `git diff --stat`，同时检查未跟踪文件内容。只检出这个提交无法获得完整项目。不要重置、清理或覆盖其他开发中的改动。测试使用临时图谱，避免读写用户日常笔记、真实密钥或长期开放监听。

## 当前已有的功能

- 桌面端使用 Vue 3、TypeScript、Tauri 2、Rust 和 SQLite，已有全文搜索、图谱备份与页面历史、视频课程、B 站目录、截图笔记、字幕与 AI 学习功能。还存在 MCP 相关实现，注意保留。
- Android 有单独的 Vue 触屏入口，共享 Rust 笔记命令。已实现日记、块编辑、草稿、查找、任务、闪卡和数据管理。桌面和手机各有独立的 SQLite 数据库。
- Windows 显式开启 5 分钟一次性配对，Android 输入配对串后手动双向同步。二维码使用手机系统扫码工具读取。传输层使用 Noise，当前交换完整逻辑快照，单条消息上限 64 MiB。
- 同步按标题匹配页面，利用块标识和双方已确认的基线判断变化。双端改动同一页时保留电脑原页，手机版本另存为带「手机冲突」的页面。删除块会传播，回收站中的页面跳过。同步写入前先备份。不能把未收到响应视为双方都已提交。
- Android 已有本机自动和手动备份、恢复为新图谱、图谱切换及系统文件选择器导入导出。进程存活时每 5 分钟检查备份。便携文件是明文 JSON，不含附件，不能当作整库快照。恢复副本会清除原来的同步身份和基线。

## 建议的后续顺序

以下为候选需求，尚未逐项确认范围。优先执行用户新指定的事项。如果用户让你按建议顺序继续，可从第一项着手。

1. **图片与附件跨端同步。** 目前同步只传正文中的引用。先打通桌面插图到手机显示，再实现手机选图、保存、回传桌面。沿用 assets 表和内容摘要，先交换清单，只传缺失文件，按块传输、校验后原子落盘。限制文件大小和路径，防止任意目录读写。保护旧版兼容性，不能把大附件直接塞进现有 JSON。检查本机备份的附件恢复行为，明确区分便携 JSON 的范围。
   - 验收应包括两端都可打开图片、相同内容不重复存储、重启可见、断线可重试、损坏文件不覆盖已有文件、未授权设备不能读取文件。用两个临时图谱，至少跑一次真实原生链路。
2. **可信设备与再次连接。** 首次仍需本人确认，增加已配对设备列表、撤销、密钥安全存储和重新配对。不要把一次性配对串长期保存，避免明文写入日志或笔记数据库。
3. **增量与自动同步。** 当前基线只用于判断合并，网络仍发送完整页面集。先支持只传变化页、确认与失败重试，再设计前台自动触发。覆盖并发编辑、双方离线修改、丢失响应、删除、恢复副本、断线后重复同步。后台运行策略和耗电需单独评估。
4. 其他候选包括异地云同步、移动端 Markdown 编辑器、视频课程和 AI、桌面小组件、任务提醒、iOS。尚未确定云端部署和账号方案。

## 主要代码入口

| 范围 | 文件 |
| --- | --- |
| 桌面、手机入口 | src/main.ts、src/mobile.ts、vite.config.ts、src/mobile/MobileApp.vue |
| 备份和配对界面 | src/mobile/MobileData.vue、src/command/recovery-panel.vue、src/command/lan-panel.vue、src/command/notes-workspace.vue |
| Rust 命令注册与平台隔离 | src-tauri/src/lib.rs、src-tauri/src/notes.rs、src-tauri/Cargo.toml |
| SQLite 与图谱 | src-tauri/src/schema.sql、src-tauri/src/sqlite.rs、src-tauri/src/notes/graphs.rs |
| 同步 | src-tauri/src/notes/lan.rs 负责连接和配对，sync.rs 中 offer、exchange、merge、finish 负责逻辑快照和合并 |
| 备份 | src-tauri/src/notes/backup.rs、history.rs、portable.rs，Android 文件桥在 src-tauri/gen/android/app/src/main/java/com/lenovo/logseqfirst/MainActivity.kt |
| 附件 | src-tauri/src/assets.rs、src-tauri/src/assets/、src-tauri/tauri.android.conf.json，移动端目前仅编入部分模块，资源路径白名单为空 |

## 验证与构建

在仓库根目录用 PowerShell 执行。先跑改动相关的最小测试。完整构建依次执行，避免多个 Cargo 或 Gradle 任务争用同一输出目录。

```powershell
npm test
npm run test:mobile
npm run build
npm run build:mobile
cargo test --locked --manifest-path src-tauri/Cargo.toml
npm run tauri -- build --debug --no-bundle
npm run android:apk
npm run android:apk -- --emulator
git diff --check
```

- Windows 已安装本地 Android 工具链，scripts/android-apk.mjs 提供路径回退以及无符号链接权限时的打包逻辑。Android 工程已初始化，勿重新初始化覆盖原生修改。调试产物副本在 src-tauri/target/sync-build/，不会随普通构建自动更新。
- 上次 Rust 常规测试 94 项通过、2 项默认跳过，前端 29 项通过。scripts/mobile-smoke.mjs 使用模拟 IPC。另在 Android 15 x86_64 模拟器实测了同步、自动和手动备份、系统文件导入导出、恢复和切换图谱。ARM64 APK 完成签名与资源校验，实体手机和真实 Wi-Fi 仍待验证。
- 跨端测试默认跳过。测试模拟器的当前临时图谱中需有包含「移动端重启验证」的块。设置 `$env:LF_EMULATOR_SYNC='1'` 后执行 `cargo test --locked --manifest-path src-tauri/Cargo.toml --lib notes::lan::tests::emulator_sync -- --ignored`。在 90 秒内将 .agent/emulator-code.tmp 的一次性内容粘贴到测试模拟器配对框中发起同步。不要打印或保存该值。上次测试模拟器若继承宿主代理，直连 10.0.2.2 会失败，单独为模拟器进程取消代理后通过。
- 本机私有的 .agent/checkpoints/mobile-app.json、.agent/checkpoints/sync-app.json 是旧阶段检查点，可能不会随 Git 分发。旧 relay.py 流程只做只读审查，实际开发可直接用 Claude Code 在此仓库进行。
