<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, reactive, ref } from 'vue'

type Side = 'left' | 'right'
type PageItem = { id: number; title: string }
type GraphItem = { id: number; name: string }

const props = defineProps<{
  activeNav: string
  recentItems: PageItem[]
  recentBusy: boolean
  hasPreview: boolean
  reviewPending: number
  favoriteItems: PageItem[]
  hasPageActions: boolean
  currentFavorite: boolean
  lightTheme: boolean
  accent: string
  editorFont: string
  editorSize: number
  globalFont: boolean
  graphName: string
  graphs: GraphItem[]
  graphId: number
}>()
const emit = defineEmits<{
  search: []
  more: []
  navigate: [label: string]
  openRecent: [id: number]
  removeRecent: [id: number]
  previewRecent: [id: number]
  menuAction: [action: string]
  switchGraph: [id: number]
}>()

const graphActions = [
  { label: '创建 DB 图谱', icon: 'M10 4a4 2 0 1 1-8 0 4 2 0 0 1 8 0z M2 4v7c0 1 2 2 4 2 M2 7c0 1 2 2 4 2 M8 11h6m-3-3v6' },
  { label: '导入已有笔记', icon: 'M10 4a4 2 0 1 1-8 0 4 2 0 0 1 8 0z M2 4v7c0 1 2 2 4 2 M2 7c0 1 2 2 4 2 M8 11l3-3 3 3m-3-3v6' },
  { label: '所有图谱', icon: 'M2 2h4v4H2z M10 2h4v4h-4z M2 10h4v4H2z M10 10h4v4h-4z' },
]
const pageActions = ['添加收藏', 'AI 梳理本页', '页面历史', '删除本页', '导出页面', '发布页面']
const workspaceActions = [
  { label: '设置', icon: 'M8 2v2m0 8v2M2 8h2m8 0h2M4 4l1 1m6 6 1 1m0-8-1 1m-6 6-1 1M11 8a3 3 0 1 1-6 0 3 3 0 0 1 6 0z' },
  { label: '插件', icon: 'M2 3h4v4H2z M2 10h4v4H2z M9 10h4v4H9z M9 5h5m-2.5-2.5v5' },
  { label: '外观', icon: 'M8 2h5v12H8z M8 4 4 3 2 12l6 2m2-3h1' },
  { label: 'AI 设置', icon: 'M8 2l1.5 3.5L13 7l-3.5 1.5L8 12l-1.5-3.5L3 7l3.5-1.5z M12.5 11l.7 1.3 1.3.7-1.3.7-.7 1.3-.7-1.3-1.3-.7 1.3-.7z' },
  { label: '回收站', icon: 'M2 4h12M6 4V2h4v2M4 4l1 10h6l1-10M7 7v4m2-4v4' },
  { label: '备份与恢复', icon: 'M2 8a6 6 0 1 0 2-4M2 1v4h4M8 5v4l3 1' },
  { label: '导出图谱', icon: 'M10 4a4 2 0 1 1-8 0 4 2 0 0 1 8 0zm-8 0v7c0 1 2 2 4 2m-4-6c0 1 2 2 4 2m-4-6c0 1 2 2 4 2' },
  { label: '导入', icon: 'M4 2h5l3 3v9H4z M9 2v3h3m-6 5 2-2 2 2m-2-2v4' },
  { label: '登录', icon: 'M11 5a3 3 0 1 1-6 0 3 3 0 0 1 6 0zM3 14v-1a5 5 0 0 1 10 0v1' },
]
const navigation = [
  { label: '日志', icon: 'M4 5h12v12H4z M4 9h12 M7 3v4 M13 3v4 M7 12h2v2H7z' },
  { label: '学习中心', icon: 'M2 4h16v11H2z M8 7l5 2.5L8 12z M7 18h6' },
  { label: '记忆卡片', icon: 'M5 6l8-3 4 10-8 3z M3 9l3 9 6-2 M11 6l2 4' },
  { label: '页面', icon: 'M7 3h5l4 4v10H7z M12 3v4h4 M4 7v12h9' },
  { label: '任务', icon: 'M4 4h12v12H4z M7 10l2 2 4-4' },
  { label: '图谱视角', icon: 'M10 8v3m0 0-4 3m4-3 4 3 M12 6a2 2 0 1 1-4 0 2 2 0 0 1 4 0z M7 16a2 2 0 1 1-4 0 2 2 0 0 1 4 0z M17 16a2 2 0 1 1-4 0 2 2 0 0 1 4 0z' },
]
const sides = ['left', 'right'] as const
const labels = { left: '左侧栏', right: '右侧栏' }
const rightTabs = computed(() => props.hasPreview ? ['目录', '页面图谱', '帮助', 'AI', '页面预览'] : ['目录', '页面图谱', '帮助', 'AI'])
const selectedTab = ref('目录')
const activeTab = computed(() => rightTabs.value.includes(selectedTab.value) ? selectedTab.value : '目录')
const defaultWidth = { left: 224, right: 304 }
const widths = reactive({ ...defaultWidth })
const drag = ref<{ side: Side; pointerId: number; startX: number; startWidth: number } | null>(null)
const graphOpen = ref(false)
const moreOpen = ref(false)
const moreButton = ref<HTMLButtonElement>()
const morePanel = ref<HTMLElement>()
const recentKey = 'logseq-first.sidebar.recent-expanded'
const recentExpanded = ref(localStorage.getItem(recentKey) !== 'false')
let graphWidthBefore: number | undefined

function saveRecentExpanded(event: Event) {
  if (!(event.currentTarget instanceof HTMLDetailsElement)) return
  recentExpanded.value = event.currentTarget.open
  localStorage.setItem(recentKey, String(recentExpanded.value))
}

function toggleMore() {
  moreOpen.value = !moreOpen.value
  if (moreOpen.value) {
    graphOpen.value = false
    emit('more')
  }
}

function chooseMenu(action: string, fromGraph = false) {
  if (fromGraph) {
    graphOpen.value = false
    document.getElementById('graph-toggle')?.focus()
  } else {
    moreOpen.value = false
    moreButton.value?.focus()
  }
  emit('menuAction', action)
}

function chooseGraph(id: number) {
  graphOpen.value = false
  document.getElementById('graph-toggle')?.focus()
  emit('switchGraph', id)
}

function closeMenusOnOutsidePress(event: PointerEvent) {
  if (!(event.target instanceof Node)) return
  if (!document.getElementById('graph-picker')?.contains(event.target)) graphOpen.value = false
  if (!moreButton.value?.contains(event.target) && !morePanel.value?.contains(event.target)) moreOpen.value = false
}

function closeMenusOnEscape(event: KeyboardEvent) {
  if (event.key !== 'Escape') return
  if (graphOpen.value) document.getElementById('graph-toggle')?.focus()
  if (moreOpen.value) moreButton.value?.focus()
  graphOpen.value = false
  moreOpen.value = false
}

function toggleSidebar(side: Side) {
  widths[side] = widths[side] ? 0 : defaultWidth[side]
}

function showPreview() {
  if (!widths.right) widths.right = defaultWidth.right
  selectedTab.value = '页面预览'
}

function maxSidebarWidth(side: Side) {
  return side === 'right' ? Math.max(514, Math.round(window.innerWidth * .66)) : defaultWidth.left
}

function expandGraph() {
  if (graphWidthBefore === undefined) {
    graphWidthBefore = widths.right
    widths.right = Math.max(widths.right, Math.round(window.innerWidth * .60))
  } else {
    widths.right = graphWidthBefore
    graphWidthBefore = undefined
  }
}

function closeGraph() {
  if (graphWidthBefore !== undefined) widths.right = graphWidthBefore
  graphWidthBefore = undefined
  selectedTab.value = '目录'
}
function showAi() {
  if (!widths.right) widths.right = defaultWidth.right
  selectedTab.value = 'AI'
}
defineExpose({ showPreview, showAi, expandGraph, closeGraph })

function beginResize(side: Side, event: PointerEvent) {
  if (event.button !== 0 || drag.value) return
  const handle = event.currentTarget as HTMLElement
  handle.setPointerCapture(event.pointerId)
  drag.value = { side, pointerId: event.pointerId, startX: event.clientX,
    startWidth: handle.parentElement!.getBoundingClientRect().width }
}

function resizeFromPointer(event: PointerEvent) {
  const current = drag.value
  if (!current || current.pointerId !== event.pointerId) return
  const distance = event.clientX - current.startX
  const width = current.startWidth + (current.side === 'left' ? distance : -distance)
  if (current.side === 'right') graphWidthBefore = undefined
  widths[current.side] = width <= 8 ? 0 : Math.min(width, maxSidebarWidth(current.side))
}

function resizeFromKeyboard(side: Side, event: KeyboardEvent) {
  const direction = side === 'left' ? 1 : -1
  const width = (event.currentTarget as HTMLElement).parentElement!.getBoundingClientRect().width
  const targets: Record<string, number> = {
    ArrowLeft: width - direction * 12, ArrowRight: width + direction * 12, Home: 0, End: maxSidebarWidth(side),
  }
  if (!Object.prototype.hasOwnProperty.call(targets, event.key)) return
  event.preventDefault()
  if (side === 'right') graphWidthBefore = undefined
  widths[side] = Math.max(0, Math.min(targets[event.key], maxSidebarWidth(side)))
  if (widths[side] === 0) void nextTick(() => document.getElementById(side + '-sidebar-toggle')?.focus())
}

function endResize(event: PointerEvent) {
  if (drag.value?.pointerId === event.pointerId) drag.value = null
}

onMounted(() => {
  document.addEventListener('pointerdown', closeMenusOnOutsidePress)
  document.addEventListener('keydown', closeMenusOnEscape)
})
onUnmounted(() => {
  document.removeEventListener('pointerdown', closeMenusOnOutsidePress)
  document.removeEventListener('keydown', closeMenusOnEscape)
})
</script>

<template>
  <div class="workspace" :class="{ resizing: drag, 'light-theme': lightTheme, 'global-editor-font': globalFont }"
    :style="{ '--left-width': widths.left + 'px', '--right-width': widths.right + 'px',
      '--accent': accent, '--editor-font': editorFont, '--editor-size': editorSize + 'px' }">
    <button id="left-sidebar-toggle" class="icon-button toggle-left" type="button" aria-controls="left-sidebar"
      :aria-expanded="widths.left > 0" aria-label="切换左侧栏" :title="widths.left ? '隐藏左侧栏' : '展开左侧栏'"
      @click="toggleSidebar('left')"><span class="toolbar-icon menu-icon" aria-hidden="true"></span></button>
    <button class="icon-button search-toggle" type="button" aria-label="搜索" title="搜索" @click="emit('search')">
      <span class="toolbar-icon search-icon" aria-hidden="true"></span>
    </button>
    <div class="columns">
      <div v-for="side in sides" v-show="widths[side] > 0 || drag?.side === side" :key="side" class="sidebar-frame" :class="side">
        <aside :id="side + '-sidebar'" class="sidebar" :aria-label="labels[side]">
          <div v-if="side === 'left'" class="navigation-content">
            <div id="graph-picker" class="graph-picker">
              <button id="graph-toggle" type="button" class="workspace-name" aria-controls="graph-options"
                :aria-expanded="graphOpen" @click="graphOpen = !graphOpen">
                <span class="workspace-mark" aria-hidden="true">
                  <svg viewBox="0 0 20 20" fill="none">
                    <path d="m6 6 7 3m-7 5 7-4" /><circle cx="4.5" cy="5" r="2" />
                    <circle cx="4.5" cy="15" r="2" /><circle cx="15" cy="10" r="2.5" />
                  </svg>
                </span>
                <span class="active-graph-name">{{ graphName }}</span>
              </button>
              <div v-show="graphOpen" id="graph-options" class="dropdown-panel graph-panel">
                <ul v-if="graphs.length > 1" class="more-options-list graph-quick-switch" aria-label="切换图谱">
                  <li v-for="graph in graphs" :key="graph.id">
                    <button type="button" :aria-current="graph.id === graphId ? 'true' : undefined"
                      :disabled="graph.id === graphId || recentBusy" @click="chooseGraph(graph.id)">
                      {{ graph.name }}<span v-if="graph.id === graphId" class="current-graph-status">当前</span>
                    </button>
                  </li>
                </ul>
                <ul class="more-options-list" aria-label="图谱选项">
                  <li v-for="action in graphActions" :key="action.label">
                    <button type="button" :disabled="recentBusy" @click="chooseMenu(action.label, true)">
                      <svg viewBox="0 0 16 16" fill="none" aria-hidden="true"><path :d="action.icon" /></svg>
                      {{ action.label }}
                    </button>
                  </li>
                </ul>
              </div>
            </div>
            <nav aria-label="工作区导航">
              <h2 class="section-label">导航</h2>
              <ul class="navigation-list">
                <li v-for="item in navigation" :key="item.label">
                  <button class="navigation-button" type="button" :aria-pressed="activeNav === item.label"
                    @click="emit('navigate', item.label)">
                    <svg viewBox="0 0 20 20" fill="none" aria-hidden="true"><path :d="item.icon" /></svg>
                    {{ item.label }}
                    <span v-if="item.label === '记忆卡片' && reviewPending" class="review-count"
                      :aria-label="'待复习 ' + reviewPending">{{ reviewPending }}</span>
                  </button>
                </li>
              </ul>
            </nav>
            <details class="sidebar-section" :open="favoriteItems.length > 0">
              <summary>收藏页面</summary>
              <ul v-if="favoriteItems.length" class="navigation-list" aria-label="收藏的页面">
                <li v-for="item in favoriteItems" :key="item.id">
                  <button class="navigation-button recent-page-title" type="button" :title="item.title"
                    @click="$event.shiftKey ? emit('previewRecent', item.id) : emit('openRecent', item.id)">
                    <span>{{ item.title }}</span>
                  </button>
                </li>
              </ul>
            </details>
            <details v-if="recentItems.length" class="sidebar-section" :open="recentExpanded" @toggle="saveRecentExpanded">
              <summary>最近使用</summary>
              <ul class="navigation-list" aria-label="最近使用的页面">
                <li v-for="item in recentItems" :key="item.id" class="recent-page">
                  <button class="navigation-button recent-page-title" type="button" :aria-describedby="'recent-hint-' + item.id"
                    :disabled="recentBusy" @click="$event.shiftKey ? emit('previewRecent', item.id) : emit('openRecent', item.id)"
                    @keydown.shift.enter.prevent="emit('previewRecent', item.id)">
                    <svg viewBox="0 0 20 20" fill="none" aria-hidden="true"><path d="M5 3h6l4 4v10H5z M11 3v4h4" /></svg>
                    <span>{{ item.title }}</span>
                  </button>
                  <span :id="'recent-hint-' + item.id" class="recent-hint" role="tooltip">在侧边栏打开 <kbd>Shift + 点击</kbd></span>
                  <button type="button" class="recent-remove" :aria-label="'从最近使用中移除「' + item.title + '」'"
                    title="从最近使用中移除，保留页面" :disabled="recentBusy" @click="emit('removeRecent', item.id)">
                    <svg viewBox="0 0 16 16" fill="none" aria-hidden="true"><path d="m5 5 6 6m0-6-6 6" /></svg>
                  </button>
                </li>
              </ul>
            </details>
            <slot name="left" />
          </div>
          <template v-else>
            <div class="right-tabs" role="group" aria-label="右侧面板">
              <button v-for="tab in rightTabs" :key="tab" type="button" :aria-pressed="activeTab === tab"
                @click="selectedTab = tab">{{ tab }}</button>
            </div>
            <slot name="right" :active-tab="activeTab" />
          </template>
        </aside>
        <div class="resize-handle" role="separator" tabindex="0" :aria-controls="side + '-sidebar'"
          :aria-valuemin="0" :aria-valuemax="maxSidebarWidth(side)" :aria-valuenow="widths[side]"
          aria-orientation="vertical" :aria-label="'拖动调整' + labels[side]"
          @pointerdown.prevent="beginResize(side, $event)" @pointermove="resizeFromPointer"
          @pointerup="resizeFromPointer" @lostpointercapture="endResize" @keydown="resizeFromKeyboard(side, $event)"></div>
      </div>
      <main class="content" aria-label="内容区">
        <button id="right-sidebar-toggle" class="icon-button toggle-right" type="button" aria-controls="right-sidebar"
          :aria-expanded="widths.right > 0" aria-label="切换右侧栏" :title="widths.right ? '隐藏右侧栏' : '展开右侧栏'"
          @click="toggleSidebar('right')"><span class="toolbar-icon panel-icon" aria-hidden="true"></span></button>
        <div class="more-anchor">
          <button ref="moreButton" class="icon-button more-toggle" type="button" aria-label="更多选项"
            aria-controls="more-options" :aria-expanded="moreOpen" title="更多选项" @click="toggleMore">
            <span class="toolbar-icon more-icon" aria-hidden="true"></span>
          </button>
          <div v-show="moreOpen" id="more-options" ref="morePanel" class="dropdown-panel more-panel" role="group" aria-label="更多选项">
            <ul class="more-options-list" aria-label="页面操作">
              <li v-for="action in pageActions" :key="action">
                <button type="button" :disabled="!hasPageActions" @click="chooseMenu(action)">
                  {{ action === '添加收藏' && currentFavorite ? '取消收藏' : action }}
                </button>
              </li>
            </ul>
            <ul class="more-options-list" aria-label="工作区操作">
              <li v-for="action in workspaceActions" :key="action.label">
                <button type="button" @click="chooseMenu(action.label)">
                  <svg viewBox="0 0 16 16" fill="none" aria-hidden="true"><path :d="action.icon" /></svg>
                  {{ action.label }}
                </button>
              </li>
            </ul>
          </div>
        </div>
        <div class="content-scroll"><slot /></div>
      </main>
    </div>
  </div>
</template>

<style scoped>
.workspace {
  --left-bg: #103b45;
  --content-bg: #082e37;
  --right-bg: #103b45;
  --divider: #33636e;
  --hover: #19535e;
  --accent: #8fcad5;
  --text: #d1e6ea;
  height: 100%;
  color: var(--text);
  color-scheme: dark;
  font: 14px/1.5 Inter,Microsoft YaHei,sans-serif;
  position: relative;
  overflow: hidden;
}

.workspace.global-editor-font {
  font-family: var(--editor-font);
}

.workspace.light-theme {
  --left-bg: #e5eff0;
  --content-bg: #f6faf9;
  --right-bg: #eaf2f2;
  --divider: #a8c1c4;
  --hover: #d7e9e9;
  --text: #17343c;
  --error-text: #a0332d;
  color-scheme: light;
}

.workspace.light-theme :deep(:is(.section-label,.sidebar-section summary,.review-count)) {
  color: #3d6068;
}

.workspace.light-theme :deep(.notes :is(h1,h2,h3,.block-text,.page-index,.page-name)) {
  color: var(--text);
}

.workspace.light-theme :deep(.notes :is(.muted,.view-count,.page-tag,.add-block,.preview-open)) {
  color: #3d6068;
}

.workspace.light-theme :deep(.notes :is(.block-text-editable,.block-body) textarea) {
  color: var(--text);
  background: var(--content-bg);
}

.workspace.light-theme :deep(.page-index :is(th,input:not([type=checkbox]),select,.view-switcher button[aria-pressed=true])) {
  color: var(--text);
  background: var(--left-bg);
  border-color: var(--divider);
}

.workspace.light-theme :deep(.page-index input::placeholder) {
  color: #4a6570;
}

.workspace.light-theme :deep(.page-index tbody tr:hover) {
  background: var(--hover);
}

.more-options-list button:disabled {
  opacity: .48;
  cursor: default;
}

.active-graph-name {
  text-overflow: ellipsis;
  white-space: nowrap;
  min-width: 0;
  overflow: hidden;
}

.graph-quick-switch {
  max-height: 156px;
  overflow-y: auto;
}

.graph-quick-switch button {
  overflow-wrap: anywhere;
  justify-content: space-between;
}

.current-graph-status {
  margin-inline-start: auto;
  font-size: .8em;
}

.icon-button {
  z-index: 2;
  width: 32px;
  height: 32px;
  color: inherit;
  font: inherit;
  cursor: pointer;
  background: 0 0;
  border: 0;
  border-radius: 4px;
  place-items: center;
  padding: 0;
  display: grid;
  position: absolute;
  top: 4px;
}

.toggle-left {
  left: 8px;
}

.toggle-right {
  right: 8px;
}

.search-toggle {
  left: 42px;
}

.more-anchor {
  z-index: 3;
  pointer-events: none;
  width: min(256px,100% - 16px);
  position: absolute;
  inset: 4px 8px 0 auto;
}

.more-toggle {
  pointer-events: auto;
  top: 0;
  right: 34px;
}

.toolbar-icon {
  width: 18px;
  height: 18px;
  display: block;
  position: relative;
}

.toolbar-icon:before,.toolbar-icon:after {
  box-sizing: border-box;
  content: "";
  position: absolute;
}

.menu-icon:before {
  background: currentColor;
  border-radius: 1px;
  height: 1.5px;
  inset: 8px 2px auto;
  box-shadow: 0 -5px,0 5px;
}

.panel-icon:before {
  border: 1.5px solid;
  border-radius: 2px;
  inset: 2px 1px;
}

.panel-icon:after {
  background: currentColor;
  width: 1.5px;
  inset: 3px 6px 3px auto;
}

.more-toggle[aria-expanded=true] {
  background: var(--hover);
}

.more-panel {
  pointer-events: auto;
  width: 100%;
  max-height: calc(100% - 40px);
  position: absolute;
  top: 32px;
  right: 0;
  overflow: auto;
}

.dropdown-panel {
  box-sizing: border-box;
  border: 1px solid var(--divider);
  background: var(--content-bg);
  border-radius: 7px;
  box-shadow: 0 5px 14px #0004;
}

.more-options-list {
  margin: 0;
  padding: 4px;
  list-style: none;
  display: grid;
}

.more-options-list+.more-options-list {
  border-top: 1px solid var(--divider);
}

.more-options-list button {
  width: 100%;
  min-height: 32px;
  color: inherit;
  font: inherit;
  text-align: left;
  background: 0 0;
  border: 0;
  border-radius: 4px;
  align-items: center;
  gap: 6px;
  padding: 4px 8px;
  display: flex;
}

.more-options-list button:hover {
  background: var(--hover);
}

.more-options-list svg {
  width: 16px;
  height: 16px;
  color: var(--accent);
  stroke: currentColor;
  stroke-width: 1.2px;
  stroke-linecap: round;
  stroke-linejoin: round;
  flex: none;
}

.more-icon:before {
  background: currentColor;
  border-radius: 50%;
  width: 3px;
  height: 3px;
  top: 7.5px;
  left: 7.5px;
  box-shadow: -5px 0,5px 0;
}

.search-icon:before {
  border: 1.5px solid;
  border-radius: 50%;
  width: 12px;
  height: 12px;
  inset: 1px auto auto 1px;
}

.search-icon:after {
  transform-origin: 0;
  background: currentColor;
  border-radius: 1px;
  width: 8px;
  height: 1.5px;
  top: 11px;
  left: 11px;
  transform: rotate(45deg);
}

.icon-button:hover {
  background: var(--hover);
}

.icon-button:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: -2px;
}

.columns {
  --left-column: min(var(--left-width), 40%);
  grid-template-columns: var(--left-column) minmax(0, 1fr) min(var(--right-width), calc(100% - var(--left-column) - min(160px, 40%)));
  grid-template-rows: minmax(0,1fr);
  height: 100%;
  display: grid;
}

.sidebar-frame,.content {
  grid-row: 1;
  min-width: 0;
}

.sidebar-frame {
  position: relative;
}

.sidebar {
  height: 100%;
  overflow: auto;
}

.navigation-content {
  padding: 44px 8px 12px;
}

.graph-picker {
  position: relative;
}

.workspace-name {
  width: 100%;
  color: inherit;
  font: inherit;
  cursor: pointer;
  background: 0 0;
  border: 0;
  border-radius: 5px;
  align-items: center;
  gap: 8px;
  padding: 4px;
  font-weight: 650;
  display: flex;
}

.workspace-name:after {
  border: solid var(--accent);
  content: "";
  border-width: 0 1px 1px 0;
  width: 5px;
  height: 5px;
  margin: 0 6px 3px auto;
  transform: rotate(45deg);
}

.workspace-name[aria-expanded=true] {
  background: var(--hover);
}

.graph-panel {
  z-index: 2;
  top: calc(100% + 2px);
  position: absolute;
  inset-inline: 0;
}

.workspace-mark svg {
  stroke: currentColor;
  stroke-width: 1.4px;
  width: 17px;
  height: 17px;
}

.workspace-mark {
  background: var(--hover);
  width: 24px;
  height: 24px;
  color: var(--accent);
  border-radius: 5px;
  place-items: center;
  font-size: 13px;
  display: grid;
}

.section-label {
  color: #9abdc5;
  margin: 12px 6px 6px;
  font-size: 12px;
  font-weight: 600;
}

.navigation-list {
  gap: 2px;
  margin: 0;
  padding: 0;
  list-style: none;
  display: grid;
}

.navigation-button,.right-tabs button {
  color: inherit;
  font: inherit;
  cursor: pointer;
  background: 0 0;
  border: 0;
  border-radius: 5px;
}

.navigation-button {
  text-align: left;
  white-space: nowrap;
  align-items: center;
  gap: 8px;
  width: 100%;
  min-height: 32px;
  padding: 4px 6px;
  display: flex;
}

.navigation-button svg {
  width: 16px;
  height: 16px;
  stroke: var(--accent);
  stroke-width: 1.25px;
  stroke-linecap: round;
  stroke-linejoin: round;
  flex: none;
}

.review-count {
  color: #b9dce1;
  font-variant-numeric: tabular-nums;
  margin-inline-start: auto;
  font-size: .75rem;
}

.sidebar-section {
  margin-top: 4px;
}

.sidebar-section summary {
  color: #9abdc5;
  white-space: nowrap;
  cursor: pointer;
  border-radius: 5px;
  justify-content: space-between;
  align-items: center;
  padding: 6px;
  font-size: 12px;
  display: flex;
}

.sidebar-section summary::-webkit-details-marker {
  display: none;
}

.sidebar-section summary:after {
  content: "";
  border: 1px solid;
  border-width: 1px 1px 0 0;
  width: 5px;
  height: 5px;
  margin-inline: 6px 4px;
  transform: rotate(45deg);
}

.sidebar-section[open] summary:after {
  transform: rotate(135deg);
}

.recent-page {
  grid-template-columns: minmax(0,1fr) 28px;
  align-items: center;
  display: grid;
  position: relative;
}

.recent-page-title span {
  text-overflow: ellipsis;
  overflow: hidden;
}

.recent-hint {
  z-index: 2;
  inset-inline: 4px;
  border: 1px solid var(--divider);
  color: #d3eaed;
  opacity: 0;
  pointer-events: none;
  background: #10343d;
  border-radius: 5px;
  justify-content: space-between;
  align-items: center;
  gap: 4px;
  padding: 5px 7px;
  font-size: 11px;
  display: flex;
  position: absolute;
  bottom: calc(100% + 3px);
}

.recent-hint kbd {
  font: inherit;
  color: #add9e0;
  white-space: nowrap;
}

.recent-page-title:is(:hover,:focus-visible)+.recent-hint {
  opacity: 1;
  transition: opacity .12s .32s;
}

.recent-remove {
  color: #9abdc5;
  opacity: 0;
  pointer-events: none;
  cursor: pointer;
  background: 0 0;
  border: 0;
  border-radius: 5px;
  place-items: center;
  width: 28px;
  height: 28px;
  padding: 0;
  display: grid;
}

.recent-page:is(:hover,:focus-within) .recent-remove {
  opacity: 1;
  pointer-events: auto;
}

.recent-remove svg {
  stroke: currentColor;
  stroke-width: 1.5px;
  stroke-linecap: round;
  width: 16px;
  height: 16px;
}@media (hover:none){

.recent-page .recent-remove {
  opacity: 1;
  pointer-events: auto;
}}

.right-tabs {
  flex-wrap: wrap;
  gap: 2px;
  padding: 4px 8px;
  display: flex;
}

.right-tabs button {
  white-space: nowrap;
  padding: 4px 8px;
}

.right-tabs button[aria-pressed=true] {
  color: var(--accent);
}

.sidebar :is(button,summary):hover,.navigation-button[aria-pressed=true] {
  background: var(--hover);
}

.sidebar :is(button,summary):focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: -2px;
}

.left {
  background: var(--left-bg);
  grid-column: 1;
}

.content {
  background: var(--content-bg);
  grid-column: 2;
  position: relative;
}

.content-scroll {
  height: 100%;
  overflow: auto;
  /* 内嵌视频播放器在侧栏模式下会占用右侧，这里让出同样宽度 */
  padding-right: var(--video-dock-space, 0px);
}

@media (forced-colors: none) {
  .content-scroll {
    --scroll-thumb: color-mix(in srgb, var(--text) 43%, var(--content-bg));
    --scroll-thumb-hover: color-mix(in srgb, var(--text) 62%, var(--content-bg));
  }

  .content-scroll::-webkit-scrollbar {
    width: 10px;
    height: 10px;
  }

  .content-scroll::-webkit-scrollbar-track,
  .content-scroll::-webkit-scrollbar-corner {
    background: transparent;
  }

  .content-scroll::-webkit-scrollbar-thumb {
    border: 1px solid transparent;
    border-radius: 999px;
    background: var(--scroll-thumb);
    background-clip: padding-box;
  }

  .content-scroll::-webkit-scrollbar-thumb:hover,
  .content-scroll::-webkit-scrollbar-thumb:active {
    background-color: var(--scroll-thumb-hover);
  }

  .content-scroll::-webkit-scrollbar-button {
    display: none;
  }

  @supports not selector(::-webkit-scrollbar) {
    .content-scroll {
      scrollbar-width: thin;
      scrollbar-color: var(--scroll-thumb) transparent;
    }
  }
}

.right {
  background: var(--right-bg);
  grid-column: 3;
}

.resize-handle {
  z-index: 1;
  cursor: col-resize;
  touch-action: none;
  width: 12px;
  position: absolute;
  inset-block: 0;
}

.left .resize-handle {
  right: -6px;
}

.right .resize-handle {
  left: 0;
}

.resize-handle:after {
  background: var(--divider);
  content: "";
  width: 1px;
  position: absolute;
  inset: 0 auto 0 50%;
}

.right .resize-handle:after {
  left: 0;
}

.resize-handle:hover:after,.resize-handle:active:after,.resize-handle:focus-visible:after {
  background: var(--accent);
  width: 2px;
}

.resizing,.resizing * {
  cursor: col-resize;
  -webkit-user-select: none;
  user-select: none;
}
</style>
