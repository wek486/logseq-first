<template>
  <section class="workspace-help" aria-label="工作区使用帮助">
    <details open>
      <summary>新建页面与页面链接</summary>
      <dl>
        <dt>新建页面</dt>
        <dd>点击左上角「搜索」或按 <kbd>Ctrl + K</kbd>，输入页面名，再点击「创建」或按 <kbd>Enter</kbd>。</dd>
        <dt>在笔记里链接页面</dt>
        <dd>点击一条文字开始编辑，输入 <code>[[读书笔记]]</code>。链接已有页面时，也可输入 <code>[[</code> 和部分页面名，用 ↑、↓ 选择补全，再按 <kbd>Enter</kbd>。</dd>
        <dd>按 <kbd>Esc</kbd> 结束编辑后，点击链接即可打开页面。页面还不存在时，点击链接会创建它。</dd>
        <dt>找回引用这页的笔记</dt>
        <dd>打开页面后，在下方的「反向链接」查看引用它的笔记，点击条目可跳回来源。</dd>
      </dl>
    </details>

    <details>
      <summary>写日志与整理笔记块</summary>
      <dl>
        <dt>打开日志</dt>
        <dd>点击左侧「日志」或按 <kbd>Ctrl + J</kbd>，在当天日志下点击「新建块」。</dd>
        <dt>编辑与移动</dt>
        <dd>点击文字编辑，支持 Markdown。编辑时按 <kbd>Enter</kbd> 新建同级块，按 <kbd>Shift + Enter</kbd> 在块内换行。</dd>
        <dd>按 <kbd>Tab</kbd> 缩进，按 <kbd>Shift + Tab</kbd> 减少缩进。拖动块左侧的圆点可调整位置，也可在编辑时按 <kbd>Alt + ↑</kbd> 或 <kbd>Alt + ↓</kbd> 上下移动。</dd>
        <dd>点击块左侧的折叠箭头，或在编辑时按 <kbd>Ctrl + ↑</kbd> 折叠、按 <kbd>Ctrl + ↓</kbd> 展开子块。</dd>
        <dt>引用、预览与评论</dt>
        <dd>打开块旁的「块操作」，选择「复制块引用」，再粘贴到另一条笔记。也可在此菜单选择「在侧栏打开」「添加评论」，或设置编号、标题、颜色和图标。</dd>
      </dl>
    </details>

    <details>
      <summary>添加图片和视频</summary>
      <dl>
        <dt>导入媒体</dt>
        <dd>将图片或视频拖到笔记，或复制文件后在编辑块时粘贴。</dd>
        <dt>查看和调整</dt>
        <dd>点击图片可放大查看。用媒体旁的操作菜单调整对齐或添加说明，拖动尺寸手柄调整大小。</dd>
        <dt>标记视频时间点</dt>
        <dd>在视频所在块下新建子块，在开头输入 <code>[01:30]</code>，后面写上说明。结束编辑后，点击时间戳可跳到视频的 1 分 30 秒。</dd>
      </dl>
    </details>

    <details>
      <summary>管理任务与复习卡片</summary>
      <dl>
        <dt>创建任务</dt>
        <dd>打开左侧「任务」并点击「新增任务」，或在编辑块时按 <kbd>Ctrl + Enter</kbd>，依次切换待办、进行中、已完成和普通笔记。</dd>
        <dt>设置日期和提醒</dt>
        <dd>在「任务」面板展开任务的「进度与截止设置」，可安排日期、设置截止时间和提前提醒。</dd>
        <dt>制作与复习记忆卡片</dt>
        <dd>在块操作菜单选择「制作闪卡」，或打开左侧「记忆卡片」并点击「新增卡片」。复习时按空格显示答案，再按 <kbd>1</kbd> 至 <kbd>4</kbd> 评分。</dd>
      </dl>
    </details>

    <details>
      <summary>查找页面与查看图谱</summary>
      <dl>
        <dt>浏览和收藏页面</dt>
        <dd>点击左侧「页面」浏览列表。打开页面后，在右上角「更多选项」中选择「添加收藏」，即可从左侧「收藏页面」快速打开。</dd>
        <dt>查看页面之间的关系</dt>
        <dd>点击左侧「图谱视角」查看整个图谱，或打开右侧的「页面图谱」查看当前页面的连接。</dd>
        <dt>创建或切换图谱</dt>
        <dd>点击左上角的图谱名称，选择「创建 DB 图谱」新增工作区，或选择已有图谱切换。</dd>
      </dl>
    </details>

    <details>
      <summary>导入、导出和恢复笔记</summary>
      <dl>
        <dt>导入笔记</dt>
        <dd>在右上角「更多选项」中选择「导入」，可打开 Markdown、纯文本或本应用导出的图谱 JSON。</dd>
        <dt>导出页面和图谱</dt>
        <dd>在同一菜单中，选择「导出页面」下载 Markdown，选择「发布页面」下载 HTML，或选择「导出图谱」下载包含页面和块文本的 JSON。</dd>
        <dt>恢复已删除的页面</dt>
        <dd>在「更多选项」中打开「回收站」，找到页面后点击「恢复」。</dd>
      </dl>
    </details>
  </section>
</template>

<style scoped>
.workspace-help {
  margin: 4px 12px 20px;
  color: var(--text);
  overflow-wrap: anywhere;
}
.workspace-help details + details {
  border-block-start: 1px solid var(--divider);
}
summary {
  padding: 9px 6px;
  cursor: pointer;
  font-weight: 650;
}
dl {
  margin: 0;
  padding: 2px 6px 14px;
  font-size: 13px;
  line-height: 1.65;
}
dt { font-weight: 650; }
dd { margin: 2px 0 0; }
dd + dd { margin-block-start: 6px; }
dd + dt { margin-block-start: 12px; }
kbd, code {
  padding: 0 3px;
  border-radius: 3px;
  background: var(--content-bg);
  color: inherit;
  font-size: .94em;
  white-space: nowrap;
}
</style>
