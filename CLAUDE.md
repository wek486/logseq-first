# Logseq First 开发交接

用户希望由 Claude Code 接手后续开发。使用中文沟通。先看用户本轮要求，再读 README.md 和当前工作树。以下进度为交接时的快照，后续修改以实际代码为准。

## 先保护现有工作

交接时（2026-12-19）的未提交成果已原样提交到分支 `claude/project-thread-grdxno` 的 `afb1011`，第一阶段开发在其后。开始前运行 `git status --short -uall`，不要重置、清理或覆盖其他开发中的改动。测试使用临时图谱，避免读写用户日常笔记、真实密钥或长期开放监听。用户本机可能正在运行 `src-tauri/target/debug/logseq-first.exe`（文件被锁），Windows 构建用 release 目录。

## 当前已有的功能

- 桌面端使用 Vue 3、TypeScript、Tauri 2、Rust 和 SQLite，已有全文搜索、图谱备份与页面历史、视频课程、B 站目录、截图笔记、字幕与 AI 学习功能。还存在 MCP 相关实现，注意保留。
- Android 有单独的 Vue 触屏入口，共享 Rust 笔记命令。已实现日记、块编辑、草稿、查找、任务、闪卡、数据管理，以及拍照、相册选图、图片插入与预览。桌面和手机各有独立的 SQLite 数据库。
- 设备身份：每台设备一个长期 X25519 密钥，id 由公钥摘要派生。身份和可信设备表在注册库 graphs.sqlite3（device_identity、trusted_devices、lan_settings），不进任何笔记图谱和备份。私钥在 Windows 凭据管理器（按数据目录区分条目）或 Android 应用私有目录 device.key；测试一律用文件。私钥丢失会生成新身份并清空可信列表。
- 配对与连接：电脑生成 `lsf2:` 一次性配对串（5 分钟，成功一次即失效，不落盘），握手 Noise NNpsk0；之后用 Noise IK，电脑只对可信列表中的手机完成握手。会话首字节 P/T 区分模式。电脑在「有已授权手机且允许自动连接」或配对期间监听（优先端口 45872，可回退），同端口 UDP 回应带自身 id 的发现广播。手机只作客户端。可信设备记录绑定了两端图谱 uid，任一端切换图谱时自动同步暂停，需手动「重新绑定」。
- 同步协议 v2（sync.rs）：手机未改动且双方基线一致的页面只发摘要（same），电脑无法确认时回 Need 要求全文。回复只含手机需写入的页面和全部页面摘要，手机写入前逐页校验，任何不符整体回滚。合并规则未变：按标题匹配，双端改同一页保留电脑原页、手机版本另存「手机冲突」页；删除块传播；回收站页面跳过；写前备份；不能把未收到响应视为双方都已提交。便携 JSON 仍是 v1 格式。
- 附件（files.rs）：笔记提交后交换「被活动页面引用且已登记」的图片清单，只传缺失内容，1 MiB 分块，写入临时文件后校验大小、SHA-256、图片类型，再在不覆盖已有文件的前提下放入 assets/ 并登记。同设备其他图谱已有的相同文件直接校验登记。中断后已完成文件保留，下次只补缺。视频不传，单文件 64 MiB 上限。手机端用 read_asset 读字节显示图片（无资源协议白名单），路径只接受内容摘要命名的图片。
- 前台自动同步（src/mobile/sync.ts）：打开应用、回到前台、编辑停止 20 秒后、每 2 分钟；编辑、选图或操作进行中时推迟。失败指数退避，电脑不在线显示为「暂不在线」。编辑器保存时带 base，若块已被同步改写则把输入另存为下一块（两端都实现）。
- Android 已有本机自动和手动备份、恢复为新图谱、图谱切换及系统文件选择器导入导出。本机备份含被登记的图片。进程存活时每 5 分钟检查备份。便携文件是明文 JSON，不含附件，不能当作整库快照。恢复副本会清除原来的同步身份和基线。

## 开发进度与后续顺序

用户在 2026-12-20 确认了三阶段路线。

**第一阶段（已实现，见下方测试说明）**：图片与附件双向同步、手机拍照相册插入预览、附件去重校验与断线补传、可信设备长期配对与撤销、增量同步、前台自动同步与状态。

已知限制：视频附件不同步；同步仍以页面为最小冲突单位；电脑监听期间同一时间只处理一个会话，未认证连接最多占用 5 秒；Android 私钥未进 Keystore；不支持后台同步；实体手机与真实 Wi-Fi、UDP 发现在真实路由器上的表现尚未验证。

**第二阶段（待做）**：移动端 Markdown 编辑器、移动端双向链接和页面引用、移动端视频课程学习中心、移动端 AI 助手、视频学习进度跨端同步、移动端任务提醒、Android 桌面小组件。

**第三阶段（待评估）**：云端同步、用户账户体系、多设备数据管理、云端备份与恢复、Web 端及 iOS 端。

## 主要代码入口

| 范围 | 文件 |
| --- | --- |
| 桌面、手机入口 | src/main.ts、src/mobile.ts、vite.config.ts、src/mobile/MobileApp.vue |
| 备份和配对界面 | src/mobile/MobileData.vue、src/command/recovery-panel.vue、src/command/lan-panel.vue、src/command/notes-workspace.vue |
| Rust 命令注册与平台隔离 | src-tauri/src/lib.rs、src-tauri/src/notes.rs、src-tauri/Cargo.toml |
| SQLite 与图谱 | src-tauri/src/schema.sql、src-tauri/src/sqlite.rs、src-tauri/src/notes/graphs.rs |
| 同步 | src-tauri/src/notes/lan.rs 负责握手、会话协议、电脑监听与发现；sync.rs 中 offer、exchange、merge、finish 负责增量快照和合并；devices.rs 设备身份与可信列表；files.rs 附件清单与校验落盘 |
| 手机同步与图片 | src/mobile/sync.ts 自动同步状态、src/mobile/native.ts 原生桥、src/mobile/images.ts 与 MobileImage.vue 图片显示、src/command/lan-panel.vue 配对与设备管理（两端共用） |
| 备份 | src-tauri/src/notes/backup.rs、history.rs、portable.rs，Android 文件桥在 src-tauri/gen/android/app/src/main/java/com/lenovo/logseqfirst/MainActivity.kt |
| 附件 | src-tauri/src/assets.rs（两端共用 save_image、read_asset，Android 另有 import_picked_image），src-tauri/src/assets/ 中剪贴板和视频仅桌面编入 |

## 验证与构建

在仓库根目录用 PowerShell 执行。先跑改动相关的最小测试。完整构建依次执行，避免多个 Cargo 或 Gradle 任务争用同一输出目录。

```powershell
npm test
npm run test:mobile
npm run build
npm run build:mobile
cargo test --locked --manifest-path src-tauri/Cargo.toml
npm run tauri -- build --no-bundle
npm run android:apk
npm run android:apk -- --emulator
git diff --check
```

- Windows 已安装本地 Android 工具链，scripts/android-apk.mjs 提供路径回退以及无符号链接权限时的打包逻辑（本机环境禁止从当前目录直接查找可执行文件，脚本用 `.\gradlew.bat` 调用）。Android 工程已初始化，勿重新初始化覆盖原生修改。调试产物副本在 src-tauri/target/sync-build/，不会随普通构建自动更新。用户本机常开着 debug 版 exe，交付用 `npm run tauri -- build --no-bundle` 生成 release 版。
- 第一阶段完成时（2026-12-20）：Rust 常规测试 98 项通过、2 项默认跳过（含配对后可信回连、撤销、图片双向传输、断线补传、篡改摘要拒绝等），前端 29 项通过，scripts/mobile-smoke.mjs 通过。注意 smoke 只是模拟 IPC，不是真实设备。
- 真实模拟器测试（Android 15 x86_64，lf_smoke，2026-12-20）：拍照经系统相机插入并预览；配对串首次同步双向收发页面，手机照片传到电脑、电脑图片传到手机且 SHA-256 一致；不输配对串的可信回连只回传电脑新增的一页、未重传图片；电脑删除授权后手机显示「电脑拒绝连接」。相册选图、实体手机、真实 Wi-Fi 与 UDP 发现尚未实测。
- 跨端测试默认跳过。测试模拟器的当前临时图谱中需有包含「移动端重启验证」的块，若要验证手机图片上传，先在手机插入一张图片并设 `$env:LF_EMULATOR_PHONE_IMAGE='1'`。设置 `$env:LF_EMULATOR_SYNC='1'` 后执行 `cargo test --locked --manifest-path src-tauri/Cargo.toml --lib notes::lan::tests::emulator_sync -- --ignored --nocapture`。在 90 秒内将 .agent/emulator-code.tmp 的一次性内容粘贴到测试模拟器「数据管理 → 局域网同步 → 添加电脑」的配对框并点「配对并同步」（可用 adb shell input text 读取文件内容输入，不要打印或保存该值）；之后 180 秒内在手机点「立即同步」完成可信回连，测试随后删除授权，再点一次「立即同步」应被拒绝。模拟器进程须取消宿主代理，否则直连 10.0.2.2 会失败。
- 本机私有的 .agent/checkpoints/mobile-app.json、.agent/checkpoints/sync-app.json 是旧阶段检查点，可能不会随 Git 分发。旧 relay.py 流程只做只读审查，实际开发可直接用 Claude Code 在此仓库进行。
