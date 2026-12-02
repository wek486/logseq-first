# Logseq First

Logseq First 是一个受 Logseq 启发的独立桌面笔记应用。它以日志和可嵌套的笔记块为入口，用双向链接把分散的记录连起来，也可以在同一个工作区管理任务和复习记忆卡片。界面使用中文，笔记和媒体保存在本机。

## 下载与安装

在 [GitHub Releases](https://github.com/wek486/logseq-first/releases/latest) 下载 Windows x64 安装包（`*_x64-setup.exe`），运行后按提示完成安装。首次打开可直接在当天的日志里写一条笔记，再输入 `[[页面名]]` 添加页面链接。

## 主要功能

| 功能 | 用法 |
| --- | --- |
| 日志与块编辑 | 按日期记录，使用 Markdown、嵌套块、拖拽排序和折叠组织内容。 |
| 页面与图谱 | 用双向链接连接页面，通过反向链接和关系图查看关联。在多个笔记图谱之间切换。 |
| 页面管理 | 搜索页面，查看最近访问和收藏，或从回收站恢复页面。 |
| 任务与复习 | 设置任务日期和提醒，把笔记块制成记忆卡片，按队列复习。 |
| 图片与视频 | 在块中插入图片和视频，为视频添加时间点标注。 |
| 导入与导出 | 导入 Markdown、纯文本或本应用导出的图谱 JSON。将页面导出为 Markdown 或 HTML，也可以导出图谱中的笔记页面。 |

## 本地开发

Windows 构建需要 Node.js 22.12+（也支持 20.19+ 的 20.x 版本）、npm、Rust stable（MSVC 工具链）、Microsoft C++ Build Tools（包含 Windows SDK）和 WebView2。Tauri 的环境安装步骤见 [Tauri 开发环境文档](https://v2.tauri.app/start/prerequisites/)。

```powershell
git clone https://github.com/wek486/logseq-first.git
cd logseq-first
npm ci
npm run tauri:dev
```

前端使用 Vue 3、TypeScript 和 Vite，桌面端使用 Tauri 2、Rust 和 SQLite。日常开发使用 `tauri:dev`，这样前端可以调用桌面端的数据库和文件接口。

```powershell
npm run build
cargo test --locked --manifest-path src-tauri/Cargo.toml
npm run tauri:build -- --bundles nsis
```

NSIS 安装包生成在 `src-tauri/target/release/bundle/nsis/`。

## 数据与备份

Windows 上的数据根目录为 `%APPDATA%\com.lenovo.logseq-first`，其中包含图谱索引、SQLite 笔记数据库和 `assets` 媒体目录。完整备份时，先退出应用，再复制整个数据目录。图谱 JSON 用于迁移笔记页面与块文本，含图片或视频的笔记应同时备份原始数据目录。
