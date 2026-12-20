# Logseq First 开发交接

用户希望由 Claude Code 接手后续开发。使用中文沟通。先看用户本轮要求，再读 README.md 和当前工作树。以下进度为交接时的快照，后续修改以实际代码为准。

## 先保护现有工作

交接时（2026-12-19）的未提交成果已原样提交到分支 `claude/project-thread-grdxno` 的 `afb1011`，第一阶段开发在其后。开始前运行 `git status --short -uall`，不要重置、清理或覆盖其他开发中的改动。测试使用临时图谱，避免读写用户日常笔记、真实密钥或长期开放监听。用户本机可能正在运行 `src-tauri/target/debug/logseq-first.exe`（文件被锁），Windows 构建用 release 目录。

## 当前已有的功能

- 桌面端使用 Vue 3、TypeScript、Tauri 2、Rust 和 SQLite，已有全文搜索、图谱备份与页面历史、视频课程、B 站目录、截图笔记、字幕与 AI 学习功能。还存在 MCP 相关实现，注意保留。
- Android 有单独的 Vue 触屏入口，共享 Rust 笔记命令。已实现日记、块编辑、草稿、查找、任务、闪卡、数据管理，以及拍照、相册选图、图片插入与预览。块正文由 src/mobile/MobileBlock.vue 复用电脑端 block-markdown.ts 渲染，编辑格式按钮和 `[[` 补全的文本变换在 src/mobile/format.ts（有单测）。桌面和手机各有独立的 SQLite 数据库。
- 设备身份：每台设备一个长期 X25519 密钥，id 由公钥摘要派生。身份和可信设备表在注册库 graphs.sqlite3（device_identity、trusted_devices、lan_settings），不进任何笔记图谱和备份。私钥在 Windows 凭据管理器（按数据目录区分条目）或 Android 应用私有目录 device.key；测试一律用文件。私钥丢失会生成新身份并清空可信列表。
- 配对与连接：电脑生成 `lsf2:` 一次性配对串（5 分钟，成功一次即失效，不落盘），握手 Noise NNpsk0；之后用 Noise IK，电脑只对可信列表中的手机完成握手。会话首字节 P/T 区分模式。电脑在「有已授权手机且允许自动连接」或配对期间监听（优先端口 45872，可回退），同端口 UDP 回应带自身 id 的发现广播。手机只作客户端。可信设备记录绑定了两端图谱 uid，任一端切换图谱时自动同步暂停，需手动「重新绑定」。
- 同步协议 v2（sync.rs）：手机未改动且双方基线一致的页面只发摘要（same），电脑无法确认时回 Need 要求全文。回复只含手机需写入的页面和全部页面摘要，手机写入前逐页校验，任何不符整体回滚。合并规则未变：按标题匹配，双端改同一页保留电脑原页、手机版本另存「手机冲突」页；删除块传播；回收站页面跳过；写前备份；不能把未收到响应视为双方都已提交。便携 JSON 仍是 v1 格式。
- 附件（files.rs）：笔记提交后交换「被活动页面引用且已登记」的图片和本地视频清单，只传缺失内容，1 MiB 分块，写入 `.sync-<sha>.part` 后校验大小、SHA-256、文件类型（图片按魔数，视频只收 MP4/WebM），再在不覆盖已有文件的前提下放入 assets/ 并登记。同设备其他图谱已有的相同文件直接校验登记。中断后已完成文件保留，未完成的 part 保留并按 Want 中的 offset 续传，不再需要的 part 下次同步时清理。图片上限 64 MiB，视频 2 GiB。电脑请求手机缺的全部附件（手机录像自动上传）；手机只请求图片和 `lan_sync_device` 的 videos 列表中的视频（用户在 MobileVideo.vue 点「下载到本机」后记入 localStorage `lf-video-requests-<图谱>`，到达后移除），其余记为 deferred。传输进度经 `lan_progress` 轮询显示。手机端用 read_asset 读字节显示图片；视频走 asset 协议（启动时把数据目录 assets/ 加入作用域），`video_file` 只接受内容摘要命名的 mp4/webm。
- 前台自动同步（src/mobile/sync.ts）：打开应用、回到前台、编辑停止 20 秒后、每 2 分钟；编辑、选图或操作进行中时推迟。失败指数退避，电脑不在线显示为「暂不在线」。编辑器保存时带 base，若块已被同步改写则把输入另存为下一块（两端都实现）。
- 手机录像（2026-12-20 加入）：MainActivity.kt 的 `record-video` 调系统相机 CaptureVideo 写入 FileProvider 缓存，`pick-media` 用系统照片选择器选图片或视频（回复 image / video），视频复制到 cache/video-in.bin 后由 `import_picked_video` 经 assets/video.rs 的 `adopt_video` 校验格式和大小、按 SHA-256 去重入库。插入的块与电脑格式相同：`{{video assets/<hash>.mp4}}{width=560 align=center} <!-- video added=… -->`。应用不申请相机和麦克风权限。
- Android 已有本机自动和手动备份、恢复为新图谱、图谱切换及系统文件选择器导入导出。本机备份含被登记的图片和视频。进程存活时每 5 分钟检查备份。便携文件是明文 JSON，不含附件，不能当作整库快照。恢复副本会清除原来的同步身份和基线。

## 开发进度与后续顺序

用户在 2026-12-20 确认了三阶段路线。

**第一阶段（已实现，见下方测试说明）**：图片与附件双向同步、手机拍照相册插入预览、附件去重校验与断线补传、可信设备长期配对与撤销、增量同步、前台自动同步与状态。用户随后追加了手机录像与视频同步（已实现）。

已知限制：电脑视频不会自动下载到手机，需逐个点「下载到本机」；下载前不检查手机剩余空间；手机拍的 HEVC 视频在未装 HEVC 扩展的 Windows 上可能无法播放；手机本机备份会再复制一份视频，并在每次备份时重新校验已有副本，视频多时占空间和时间；同步仍以页面为最小冲突单位；电脑监听期间同一时间只处理一个会话，未认证连接最多占用 5 秒；Android 私钥未进 Keystore；不支持后台同步；实体手机与真实 Wi-Fi、UDP 发现在真实路由器上的表现尚未验证。

**第二阶段（进行中）**：已完成移动端任务提醒（src/mobile/reminders.ts 由 list_tasks 算出提醒计划并整体交给原生 `remind:`；Reminders.kt 存入私有 SharedPreferences，只给最早一条设系统闹钟，触发时按 key 去重发通知后排下一条，开机、应用更新、改时间时重排；点通知经 `take-target` 打开任务所在页；手机端只读写已有的 task_timing，没有数据库变更，2026-12-20 模拟器实测通过）。已完成移动端 Markdown 编辑器（渲染、格式按钮、任务勾选）和双向链接与页面引用（`[[` 补全、链接跳转与返回栈、页尾引用列表、网页链接经原生 `open:` 交给系统浏览器，只放行 http/https/mailto），2026-12-20 模拟器实测通过。待做：移动端视频课程学习中心、视频学习进度跨端同步、移动端 AI 助手、Android 桌面小组件。已知限制：手机编辑仍是纯文本框加格式按钮，不是所见即所得；页尾引用不显示块引用 `((id))` 的来源；`[[` 补全按标题前缀和包含匹配，不支持拼音。

**第三阶段（待评估）**：云端同步、用户账户体系、多设备数据管理、云端备份与恢复、Web 端及 iOS 端。

## 主要代码入口

| 范围 | 文件 |
| --- | --- |
| 桌面、手机入口 | src/main.ts、src/mobile.ts、vite.config.ts、src/mobile/MobileApp.vue |
| 备份和配对界面 | src/mobile/MobileData.vue、src/command/recovery-panel.vue、src/command/lan-panel.vue、src/command/notes-workspace.vue |
| Rust 命令注册与平台隔离 | src-tauri/src/lib.rs、src-tauri/src/notes.rs、src-tauri/Cargo.toml |
| SQLite 与图谱 | src-tauri/src/schema.sql、src-tauri/src/sqlite.rs、src-tauri/src/notes/graphs.rs |
| 同步 | src-tauri/src/notes/lan.rs 负责握手、会话协议、电脑监听与发现；sync.rs 中 offer、exchange、merge、finish 负责增量快照和合并；devices.rs 设备身份与可信列表；files.rs 附件清单与校验落盘 |
| 手机同步与媒体 | src/mobile/sync.ts 自动同步状态与视频下载请求、src/mobile/native.ts 原生桥、src/mobile/images.ts 媒体标记解析、MobileImage.vue 图片显示、MobileVideo.vue 视频播放与下载请求、src/command/lan-panel.vue 配对与设备管理（两端共用） |
| 备份 | src-tauri/src/notes/backup.rs、history.rs、portable.rs，Android 文件桥在 src-tauri/gen/android/app/src/main/java/com/lenovo/logseqfirst/MainActivity.kt |
| 附件 | src-tauri/src/assets.rs（两端共用 save_image、read_asset，Android 另有 import_picked_image、import_picked_video、video_file），src-tauri/src/assets/video.rs 两端编入（导入命令和剪贴板仅桌面），clipboard 仅桌面 |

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
- 第二阶段任务提醒（2026-12-20）：前端单元 37 项通过，mobile-smoke 覆盖设置截止与提醒、首次请求通知权限、交给原生的提醒计划、点通知跳转、完成后撤销提醒。模拟器（Android 15）实测：授权对话框、应用在后台时按时弹出提前提醒、点通知打开并标出任务（热启动和冷启动）、重装和重启后不打开应用仍按时弹出到期提醒。未授予准时闹钟时系统窗口约 1 到 2 分钟。实体手机、厂商省电策略（如国产系统的后台限制）未测。
- 第二阶段 Markdown 与双向链接（2026-12-20）：前端单元 33 项通过，mobile-smoke 覆盖格式按钮保持焦点、`[[` 补全、链接跳转返回、页尾引用、编辑时整页不可滚动（隐藏按钮须定位在正文内，否则键盘弹出时编辑栏会被推出屏幕）。模拟器实测了以上全部和系统浏览器打开网页链接；实体手机未测。
- 加入手机录像后（2026-12-20）：Rust 常规测试 100 项通过、2 项默认跳过（含配对后可信回连、撤销、图片和视频双向传输、视频按需下载、断线续传、篡改摘要拒绝等），前端 29 项通过，scripts/mobile-smoke.mjs 通过（含录像插入、下载请求、移除电脑后状态条清空）。注意 smoke 只是模拟 IPC，不是真实设备。
- 真实模拟器测试（Android 15 x86_64，lf_smoke，2026-12-20）：拍照经系统相机插入并预览；配对串首次同步双向收发页面，手机照片传到电脑、电脑图片传到手机且 SHA-256 一致；不输配对串的可信回连只回传电脑新增的一页、未重传图片；电脑删除授权后手机显示「电脑拒绝连接」。同日录像追加测试：系统相机录像插入并在手机内播放，相册（系统照片选择器）选视频插入，配对同步把手机录像传到电脑，电脑视频首轮不下发，点「下载到本机」后的可信回连只传这一个视频且 SHA-256 一致并可播放，撤销后被拒绝。相册选图片、实体手机、真实 Wi-Fi 与 UDP 发现尚未实测。
- 跨端测试默认跳过。测试模拟器的当前临时图谱中需有包含「移动端重启验证」的块，若要验证手机图片上传，先在手机插入一张图片并设 `$env:LF_EMULATOR_PHONE_IMAGE='1'`；验证手机录像上传，先在手机录一段视频并设 `$env:LF_EMULATOR_PHONE_VIDEO='1'`；验证电脑视频按需下载，设 `$env:LF_EMULATOR_DESKTOP_VIDEO` 为一个本地 MP4 路径，此时第二轮需在手机查找页面「电脑端视频验证」并点「下载到本机」（它会立即发起同步）代替「立即同步」。设置 `$env:LF_EMULATOR_SYNC='1'` 后执行 `cargo test --locked --manifest-path src-tauri/Cargo.toml --lib notes::lan::tests::emulator_sync -- --ignored --nocapture`。在 90 秒内将 .agent/emulator-code.tmp 的一次性内容粘贴到测试模拟器「数据管理 → 局域网同步 → 添加电脑」的配对框并点「配对并同步」（不要打印或保存该值。adb shell input text 会被输入法自动更正改坏，可靠的做法是 adb forward 到 WebView 的 webview_devtools_remote 套接字，用 CDP 给 textarea 赋值并派发 input 事件）；之后 180 秒内在手机点「立即同步」完成可信回连，测试随后删除授权，再点一次「立即同步」应被拒绝。模拟器进程须取消宿主代理，否则直连 10.0.2.2 会失败。
- 本机私有的 .agent/checkpoints/mobile-app.json、.agent/checkpoints/sync-app.json 是旧阶段检查点，可能不会随 Git 分发。旧 relay.py 流程只做只读审查，实际开发可直接用 Claude Code 在此仓库进行。
