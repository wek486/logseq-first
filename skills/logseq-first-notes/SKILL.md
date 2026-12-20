---
name: logseq-first-notes
description: 用户要把对话内容记到 logseq-first 笔记（今天日志、某个页面、闪卡、待办）、要查自己的笔记，或让你配置/连接 logseq-first 的 MCP 时使用。
---

# 把对话记进 logseq-first

logseq-first 是用户本机的大纲笔记应用，通过 MCP 服务提供工具：search_notes、read_page、read_journal、list_tasks、append_to_journal、insert_blocks、create_tasks，以及在「可修改」权限下的 set_task_dates、update_block。

## 还没连接时（用户说“帮我配置 logseq mcp”）

你能运行终端命令时，按下面做；不能运行命令（例如普通聊天窗口）时，告诉用户打开 logseq-first →「AI → 设置 → 一键连接 AI 客户端」点「连接」。

1. 找到程序。Windows 在 PowerShell 里运行：
   `Get-ChildItem "$env:LOCALAPPDATA","$env:ProgramFiles" -Filter logseq-first.exe -Recurse -Depth 3 -ErrorAction SilentlyContinue | Select-Object -First 1 -ExpandProperty FullName`
   macOS 一般是 `/Applications/logseq-first.app/Contents/MacOS/logseq-first`。找不到就请用户从应用的 MCP 设置里复制路径。
2. 运行 `"<程序路径>" --mcp-install`，它会把 logseq-first 写进本机找到的所有客户端（Claude Desktop、Claude Code、Cursor、VS Code），原配置先备份，不需要令牌。只想接一个时在后面加客户端名：claude-desktop、claude-desktop-store、claude-code、cursor、vscode；`--mcp-clients` 列出能接的客户端。
3. 把输出里每个客户端的下一步告诉用户（例如 Claude Desktop 要完全退出再打开，Claude Code 要新开会话）。应用没开着也没关系，第一次调用时会自动打开。

## 什么时候写

- 只在用户明确说“记下来”“写进今天日志”“记到某页”“做成闪卡”“加个待办”时写入。普通问答不要写。
- 没说写到哪：写进今天的日志（append_to_journal）。
- 说了页面：用 insert_blocks 写到那一页末尾。

## 写之前

1. 用 search_notes（scope 设为 page）查已有页面名。能对上就用原名，例如已有「Elasticsearch」就写 [[Elasticsearch]]，不要再造 [[ES]]。
2. 要接在某个块后面或下面时，先 read_page，用返回的 `[数字]` 块 id。
3. 确实没有对应页面时才让 insert_blocks 新建（create_page 设为 true），并告诉用户新建了哪一页。

## 怎么写

- 大纲格式：每行 `- ` 开头，子项缩进两个空格，最多四层。
- 记一段对话：一个概括性的父块，下面 2 到 7 个要点子块。结论、代码要点、待办分开写，不要整段照抄。
- 链接 [[页面名]]、标签 #标签，会自动生成反向链接。
- 闪卡：`- 问题 #card`，答案写在它的子块里。
- 待办：以 TODO 开头。有日期就用 create_tasks，填 scheduled 或 deadline（YYYY-MM-DD）。
- 视频时间点：[mm:ss] 或 [mm:ss-mm:ss]。
- 带 #私密 的内容看不到也改不了，不要尝试绕过。

## 写完

告诉用户写到了哪一页、写了几条。用户不满意时，用 update_block 修改（需要「可修改」权限），或请用户在应用里删除带 🤖 图标的块。

## 示例

用户：“把刚才讲的 search_after 记到 Elasticsearch 页”

1. search_notes {"query": "Elasticsearch", "scope": "page"} → 找到「Elasticsearch」。
2. insert_blocks {"page": "Elasticsearch", "markdown": "- search_after 深度分页\n  - 用上一页最后一条文档的 sort 值作为下一次的 search_after\n  - 排序字段要唯一，常加 _id 兜底\n  - 和 from+size 相比不受 max_result_window 限制"}
3. 回复：“已写到「Elasticsearch」页，1 个父块和 3 条要点。”
