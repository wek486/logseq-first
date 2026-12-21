# Logseq First 开发交接

用户希望由 Claude Code 接手后续开发，使用中文沟通。先看用户本轮要求，再读本文件、README.md 和当前工作树；本文是最近一次交付时的快照，与代码冲突时以代码为准。

## 工作守则

- 交接时（2026-12-19）的未提交成果在分支 `claude/project-thread-grdxno` 的 `afb1011`，之后的开发都在这个分支。开始前运行 `git status --short -uall`，不要重置、清理或覆盖其他开发中的改动。
- 测试使用临时图谱，避免读写用户日常笔记、真实密钥或长期开放监听。
- 用户本机常开着 `src-tauri/target/debug/logseq-first.exe`（文件被锁），交付用 release 版。
- Android 工程已初始化，勿重新初始化覆盖原生修改。
- 每个可交付阶段：实际测试并审查代码，区分完成/未完成与模拟/真实测试，重建 Windows EXE 和 Android APK，更新 README.md 和本文的进度。

## 进度（用户 2026-12-20 确认的三阶段路线）

| 阶段 | 状态 |
| --- | --- |
| 第一阶段 | 已完成：图片与附件双向同步、手机拍照相册插入预览、附件去重校验与断线补传、可信设备长期配对与撤销、增量同步、前台自动同步与状态；追加的手机录像与视频同步也已完成。 |
| 第二阶段 | 已完成：移动端 Markdown 编辑器、双向链接和页面引用、任务提醒、移动端视频课程学习中心、视频学习进度跨端同步、移动端 AI 助手、Android 桌面小组件（待办列表加快速记录）。 |
| 发布 | v0.2.0（2026-12-20）：安卓首个正式签名版 + 桌面 MSI，GitHub Release。 |
| 第三阶段 | 待评估（方案文档已给用户，推荐自带 WebDAV/S3 加端到端加密，等用户确认存储和加密选择）：云端同步、用户账户体系、多设备数据管理、云端备份与恢复、Web 端及 iOS 端。 |

已知限制：
- 同步：以页面为最小冲突单位；电脑视频要在手机逐个点「下载到本机」，下载前不检查剩余空间；手机 HEVC 视频在未装扩展的 Windows 上可能无法播放；手机本机备份会再复制一份视频并每次重新校验；电脑监听期间同一时间只处理一个会话，未认证连接最多占用 5 秒；Android 私钥未进 Keystore；不支持后台同步。
- 手机编辑：纯文本框加格式按钮，不是所见即所得；页尾引用不显示块引用 `((id))` 的来源；`[[` 补全不支持拼音。
- 提醒：未授予准时闹钟时可能晚 1 到 2 分钟；只提醒当前图谱。
- 小组件：只显示当前图谱，最多 5 行，不能在小组件上直接勾选；安装后要先打开一次应用；过午夜后「今天/明天」标签最多晚 1 小时更新；强制停止应用后要重新打开应用小组件才能点；颜色固定浅色，不跟随深色模式。
- AI：手机只能对整页操作，不能选块；Key 存应用私有目录 ai-keys.json（应用已关闭系统备份），未进 Keystore；手机 TLS 只信任内置 Mozilla 根证书，用户自装证书（公司代理）无效；手机本机地址指手机自己；AI 设置在两端各存 localStorage，不同步；加入 AI 后 ARM64 APK 从 75 MB 增到 95 MB。
- 学习：手机不能新建或编辑课程；B 站嵌入读不到进度，只能手动学完；从课时页打开笔记页再返回会回到学习首页；字幕和截图笔记不同步；带学习同步的新手机连旧电脑会报格式不兼容。
- 未实测：实体手机、真实 Wi-Fi 与 UDP 发现、相册选图片、厂商省电策略对提醒的影响、手机上的 YouTube 嵌入播放。

## 架构要点

- 桌面端 Vue 3 + TypeScript + Tauri 2 + Rust + SQLite：全文搜索、图谱备份与页面历史、视频课程、B 站目录、截图笔记、字幕与 AI 学习，另有 MCP 实现，注意保留。
- Android 是单独的 Vue 触屏入口，共享 Rust 笔记命令（lib.rs 的 `note_handler!` 是两端共用白名单，Android 额外命令另列）。桌面和手机各有独立 SQLite 数据库。手机功能：日记、块编辑与草稿、查找、任务与提醒、闪卡、学习中心、AI 助手、数据管理、拍照录像、相册图片视频、同步。courses.rs 和 notes/video.rs 两端都编译，手机也维护 block_videos 索引；课程增删改、字幕、截帧、AI 生成只在电脑。
- 手机正文由 MobileBlock.vue 复用电脑端 src/command/block-markdown.ts 渲染；格式按钮和 `[[` 补全的文本变换在 src/mobile/format.ts。点链接进页面时把当前页压入返回栈 `trail`；页尾引用来自 `list_backlinks`。
- 原生桥：MainActivity.kt 的 WebMessageListener「NoteDocuments」，JS 端 src/mobile/native.ts 的 `nativeText` 排队，一次只有一个请求。动作：export/import、pick-image/pick-media/take-photo/record-video、`open:<url>`（只放行 http/https/mailto）、`remind:<json>`、remind-status、notify-permission、exact-settings、take-target。
- 任务提醒：src/mobile/reminders.ts 用 `list_tasks` 算出提醒计划（截止前、到期、只有日期的截止日和计划日早上 9 点，私密任务隐去文字）整体交给原生；Reminders.kt 存在私有 SharedPreferences，只给最早一条设系统闹钟，触发时按 key 去重发通知再排下一条，开机、应用更新、改时间时重排。手机只读写已有的 task_timing。
- 桌面小组件：同一次 `refreshReminders` 还把 `widgetItems` 快照（总数和前 8 条，私密已打码，when 为截止时刻或日期当天 0 点）经 `widget:` 交给原生；TaskWidget.kt 的 Widget 存私有 SharedPreferences「task-widget」，绘制时算今天/明天/已超时标签，提醒闹钟触发、开机时顺带重绘，另有每小时 updatePeriodMillis。点行带 task_page/task_block，点「＋ 记一笔」带 quick_capture，MainActivity 转成 take-target 的 `page:block` 或 `capture`，网页端打开今天日记并 add()。PendingIntent 用独立 action，避免和通知的 Intent 相等互相覆盖。
- 设备身份：每台设备一个长期 X25519 密钥，id 由公钥摘要派生；身份和可信设备在注册库 graphs.sqlite3（device_identity、trusted_devices、lan_settings），不进笔记图谱和备份。私钥在 Windows 凭据管理器（按数据目录区分）或 Android 私有目录 device.key；测试一律用文件。私钥丢失会生成新身份并清空可信列表。
- 配对：电脑生成 `lsf2:` 一次性配对串（5 分钟，成功一次即失效，不落盘），握手 Noise NNpsk0；之后用 Noise IK，电脑只对可信手机完成握手。会话首字节 P/T 区分模式。电脑在「有已授权手机且允许自动连接」或配对期间监听（优先 45872，可回退），同端口 UDP 回应发现广播。手机只作客户端。可信记录绑定两端图谱 uid，任一端切换图谱时自动同步暂停，需「重新绑定」。
- 同步协议 v2（sync.rs）：手机未改动且基线一致的页面只发摘要，电脑无法确认时回 Need。回复只含手机需写入的页面和全部摘要，手机逐页校验，不符整体回滚。按标题匹配，双端改同一页保留电脑原页、手机版本另存「手机冲突」页；删除块传播；回收站页面跳过；写前备份；不能把未收到响应视为双方都已提交。task_timing 随块同步。便携 JSON 仍是 v1。
- AI（src-tauri/src/ai.rs 及 ai/）：电脑和 Android 共用。模式 outline/summary/cards/chapters/ask（ask 必须带问题，只按笔记回答）。ai/http.rs 给出 reqwest 构造器：电脑用 native-tls；Android 用 rustls + ring + webpki-roots（tls_backend_preconfigured），Claude 走 anthropic SDK 的 `http_client` 注入同一客户端。ai/keys.rs：电脑用 keyring，Android 用 `keys::init` 指定的文件。手机界面 src/mobile/MobileAi.vue 复用 src/command/ai/ai-settings.ts，只整页，结果插到页尾并定位；系统返回键先关助手。手机命令白名单有 ai_preview、ai_organize、ai_cancel、ai_insert_result、ai_set_key、ai_key_status、ai_test_provider（不含字幕生成）。
- 学习同步（notes/study_sync.rs）：Envelope 和 Reply 带可选 `study`（旧手机不带也能连新电脑）。视频用自然键 `平台:编号:分P`，课程用小写名（与 SQLite lower 一致，只折叠 ASCII），课时块用 sync_keys uid。schema 的触发器把修改时间写进 study_stamps（pos:、mark:、course:、goal，删除课程记 gone=1）。合并按条取较新，平局电脑保留本机、手机接受电脑的合并结果；watched 取较大值；只累计时长不算改标记。电脑先写页面再合并学习记录；手机 finish 比较 offer 时去掉 study，播放中写进度不算笔记修改。对方没有的视频或块跳过，下一轮再补。
- 附件（files.rs）：交换「被活动页面引用且已登记」的图片和本地视频清单，只传缺失内容，1 MiB 分块写 `.sync-<sha>.part`，校验大小、SHA-256、类型（图片魔数，视频只收 MP4/WebM），不覆盖已有文件。按 Want 的 offset 续传。图片上限 64 MiB，视频 2 GiB。电脑请求手机缺的全部附件；手机只请求图片和 localStorage `lf-video-requests-<图谱>` 里的视频。进度经 `lan_progress` 轮询。
- 前台自动同步（src/mobile/sync.ts）：打开、回到前台、编辑停止 20 秒、每 2 分钟；编辑或操作进行中推迟；失败指数退避。编辑器保存带 base，块已被同步改写时把输入另存为下一块。
- 手机媒体：`record-video` 调系统相机写入 FileProvider 缓存；`pick-media` 用系统照片选择器；视频经 `import_picked_video` → assets/video.rs `adopt_video` 校验并按 SHA-256 去重入库，块格式与电脑相同。应用不申请相机和麦克风权限，申请通知、准时闹钟和开机广播权限。
- 手机备份：本机自动和手动备份（含登记的图片和视频）、恢复为新图谱、图谱切换、系统文件选择器导入导出便携 JSON（不含附件）。恢复副本清除原同步身份和基线。

## 主要代码入口

| 范围 | 文件 |
| --- | --- |
| 入口 | src/main.ts、src/mobile.ts、vite.config.ts、src/mobile/MobileApp.vue |
| 手机界面 | src/mobile/MobileBlock.vue、MobileAi.vue、MobileTasks.vue、MobileSearch.vue、MobileReview.vue、MobileData.vue、MobileImage.vue、MobileVideo.vue、MobileStudy.vue、format.ts、reminders.ts、sync.ts、images.ts、native.ts |
| 桌面界面 | src/command/notes-workspace.vue、block-markdown.ts、task-timing.vue、lan-panel.vue（两端共用）、recovery-panel.vue、src/command/video/ |
| Rust 命令与平台隔离 | src-tauri/src/lib.rs、notes.rs、notes/task_timing.rs、Cargo.toml |
| SQLite 与图谱 | src-tauri/src/schema.sql、sqlite.rs、notes/graphs.rs |
| 同步 | notes/lan.rs（握手、会话、监听、发现）、notes/sync.rs、notes/study_sync.rs、notes/devices.rs、notes/files.rs |
| 备份 | notes/backup.rs、history.rs、portable.rs |
| 附件 | src-tauri/src/assets.rs、assets/video.rs；clipboard 仅桌面 |
| Android 原生 | src-tauri/gen/android/app/src/main/java/com/lenovo/logseqfirst/MainActivity.kt、Reminders.kt、TaskWidget.kt（布局 res/layout/task_widget*.xml）、AndroidManifest.xml |

## 验证与构建

在仓库根目录执行，先跑改动相关的最小测试；完整构建依次执行，避免多个 Cargo 或 Gradle 任务争用输出目录。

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

- 正式版：`npm run android:apk -- --release`（加 `--emulator` 出 x86_64），签名读 `%USERPROFILE%\.logseq-first-signing\keystore.properties`（或 `LF_ANDROID_SIGNING`），仓库外，不要打印或提交其中的口令；以后每个版本必须用同一密钥。调试版 debuggable，不能发布。桌面发布包用 `npm run tauri -- build --bundles msi`，产物在 src-tauri/target/release/bundle/msi/。发版要同时改 package.json、package-lock.json、tauri.conf.json、Cargo.toml/Cargo.lock 的版本号，tauri.properties 由 CLI 生成。
- scripts/android-apk.mjs 提供工具链路径回退和无符号链接权限时的打包（本机禁止从当前目录查找可执行文件，用 `.\gradlew.bat`）。产物：release EXE 在 src-tauri/target/release/，ARM64 APK 在 src-tauri/gen/android/app/build/outputs/apk/arm64/debug/，模拟器用 x86_64 目录。
- 用户 git 配置和环境变量里的代理指向未运行的 127.0.0.1，cargo 下载新依赖会失败：在 Git Bash 用 `env -u HTTPS_PROXY -u HTTP_PROXY CARGO_HTTP_PROXY= cargo fetch --manifest-path src-tauri/Cargo.toml`，推送同理去掉代理；不要改用户的 git 配置。
- scripts/mobile-smoke.mjs 用 Playwright 加模拟 IPC 和模拟原生桥测手机界面，不是真实设备。
- 最近结果（2026-12-20）：Rust 104 项通过、2 项默认跳过；前端单元 38 项；mobile-smoke 通过（含学习页、AI 助手、小组件快照和快速记录）。模拟器（Android 15 x86_64 AVD lf_smoke）实测过：拍照、录像、相册选视频、配对与可信回连、撤销、图片视频双向传输且 SHA-256 一致、视频按需下载；Markdown 渲染、格式按钮、`[[` 补全、链接跳转返回、页尾引用、外部链接；任务提醒的授权、后台按时通知、点通知冷热启动跳转、重装和重启后仍按时通知；学习中心（真实同步：电脑课程、学完标记、每日目标到手机，手机学完和时间点笔记回电脑；B 站嵌入显示；本地视频播放保存进度和时长）；AI 助手（adb reverse 到本机 OpenAI 兼容模拟服务：测试连接、流式提问、停止、插入并定位、返回键；用假 Key 经真实 HTTPS 访问 DeepSeek 和 Anthropic 均得到 401，证明手机 TLS 可用）；桌面小组件（从启动器添加到桌面、私密打码、今天/明天/已超时标签、点任务冷热启动定位、记一笔、勾选后刷新、覆盖安装后保留）。v0.2.0 正式版：ARM64 APK 14.6 MB（R8 开启），apksigner 校验通过、versionCode 2000、不可调试；x86_64 正式版装到模拟器后实测启动、记一笔、任务页、小组件添加与点任务跳转、AI 页、数据管理和局域网同步页均正常，logcat 无崩溃；未在正式版上重跑跨端同步。MSI 由 `tauri build --bundles msi` 产出。

### 模拟器操作

- 模拟器进程须取消宿主代理，否则直连 10.0.2.2 会失败。
- `adb shell input text` 会被输入法自动更正改坏；需要填值时 adb forward 到 `webview_devtools_remote_<应用 pid>`（用 `pidof com.lenovo.logseqfirst`，别的 WebView 应用有自己的套接字），用 CDP 赋值并派发 input 事件。lf_smoke 上屏幕坐标约为 CSS 坐标 × 2.75，再加约 136 像素状态栏。
- 跨端同步测试默认跳过。临时图谱中需有包含「移动端重启验证」的块。验证手机图片上传先在手机插入图片并设 `$env:LF_EMULATOR_PHONE_IMAGE='1'`；手机录像上传先录一段并设 `$env:LF_EMULATOR_PHONE_VIDEO='1'`；电脑视频按需下载设 `$env:LF_EMULATOR_DESKTOP_VIDEO` 为本地 MP4 路径，第二轮在手机打开页面「电脑端视频验证」点「下载到本机」代替「立即同步」。验证学习同步设 `$env:LF_EMULATOR_STUDY='1'`，电脑建「模拟器课程」两课（第 1 课已学完），第二轮前在手机「学习」里打开第 2 课记一条时间点笔记并「标为学完」。手机上残留的旧测试电脑会在同一地址抢先连接导致第二轮失败，先在手机移除；每次用新的临时图谱。设 `$env:LF_EMULATOR_SYNC='1'` 后执行 `cargo test --locked --manifest-path src-tauri/Cargo.toml --lib notes::lan::tests::emulator_sync -- --ignored --nocapture`，90 秒内把 .agent/emulator-code.tmp 的一次性内容填入手机「数据管理 → 局域网同步 → 添加电脑」的配对框（不要打印或保存该值）并点「配对并同步」；之后 180 秒内点「立即同步」完成可信回连，测试随后删除授权，再点一次应被拒绝。
- .agent/ 不进 Git，里面有旧阶段日志和检查点，当前检查点是 .agent/checkpoints/phase2.json。
