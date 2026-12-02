<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import { formatJournalTitle } from './journal-date'

type PageEntry = {
  id: number
  title: string
  journal_day: string | null
  backlinks: number
  tags: string[]
  created_at: string
  updated_at: string
}
type Column = 'title' | 'backlinks' | 'tags' | 'created_at' | 'updated_at'
type PageView = {
  id: string; name: string; kind: 'all' | 'notes' | 'journals'; tag: string
  query: string; sort: Column; descending: boolean; hidden: Column[]
}
type Menu = 'sort' | 'filter' | 'columns' | 'view'

const props = defineProps<{ pages: PageEntry[] }>()
const emit = defineEmits<{ open: [id: number]; preview: [id: number]; create: [] }>()
const columns: { key: Column; label: string }[] = [
  { key: 'title', label: '页面名称' },
  { key: 'backlinks', label: '双向链接' },
  { key: 'tags', label: '标签' },
  { key: 'created_at', label: '创建日期' },
  { key: 'updated_at', label: '更新日期' },
]
const storageKey = 'logseq-first.page-index.views'
const defaultView: PageView = {
  id: 'all', name: '全部', kind: 'all', tag: '', query: '', sort: 'created_at', descending: true, hidden: [],
}
const stored = JSON.parse(localStorage.getItem(storageKey) || 'null') as { views: PageView[]; active: string } | null
const views = ref<PageView[]>(stored?.views?.length ? stored.views : [{ ...defaultView }])
const active = ref(stored?.active ?? 'all')
const current = computed(() => views.value.find(({ id }) => id === active.value) ?? views.value[0])
const menu = ref<Menu>()
const viewNameInput = ref<HTMLInputElement>()
const tagOptions = computed(() => [...new Set(props.pages.flatMap(({ tags }) => tags))].sort())
const shownColumns = computed(() => columns.filter(({ key }) => !current.value.hidden.includes(key)))
const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' })
const localTime = new Intl.DateTimeFormat('sv-SE', { dateStyle: 'short', timeStyle: 'short' })

watch([views, active], () => {
  localStorage.setItem(storageKey, JSON.stringify({ views: views.value, active: active.value }))
}, { deep: true })

function title(page: PageEntry) {
  return page.journal_day ? formatJournalTitle(page.journal_day) : page.title
}

const rows = computed(() => {
  const settings = current.value
  const query = settings.query.trim().toLowerCase()
  function sortValue(page: PageEntry) {
    if (settings.sort === 'title') return title(page)
    if (settings.sort === 'tags') return page.tags.join(' ')
    return page[settings.sort]
  }
  return props.pages.filter((page) => {
    const matchesKind = settings.kind === 'all' || Boolean(page.journal_day) === (settings.kind === 'journals')
    const matchesQuery = [title(page), page.title, ...page.tags].some((value) => value.toLowerCase().includes(query))
    return matchesKind && matchesQuery && (!settings.tag || page.tags.includes(settings.tag))
  }).sort((a, b) => {
    const left = sortValue(a)
    const right = sortValue(b)
    const order = typeof left === 'number' && typeof right === 'number'
      ? left - right : collator.compare(String(left), String(right))
    return order * (settings.descending ? -1 : 1) || b.id - a.id
  })
})

function formatDate(value: string) {
  const date = new Date(value.replace(' ', 'T') + 'Z')
  return Number.isNaN(date.getTime()) ? value : localTime.format(date)
}

function sortBy(key: Column) {
  current.value.descending = current.value.sort === key ? !current.value.descending : key.endsWith('_at')
  current.value.sort = key
}

function toggleMenu(value: Menu) {
  menu.value = menu.value === value ? undefined : value
}

function selectView(id: string) {
  active.value = id
  menu.value = undefined
}

async function addView() {
  const id = crypto.randomUUID()
  views.value.push({ ...current.value, id, name: '新建视图', hidden: [...current.value.hidden] })
  active.value = id
  menu.value = 'view'
  await nextTick()
  viewNameInput.value?.select()
}

function removeView() {
  views.value = views.value.filter(({ id }) => id !== active.value)
  active.value = 'all'
  menu.value = undefined
}
</script>

<template>
  <section class="page-index" aria-label="页面索引" @keydown.esc="menu = undefined">
    <header class="index-header">
      <h1>页面</h1>
      <button type="button" class="new-page" @click="emit('create')">＋ 新建页面</button>
    </header>
    <div class="index-tools">
      <div class="view-switcher" aria-label="页面视图">
        <button v-for="preset in views" :key="preset.id" type="button"
          :aria-pressed="current.id === preset.id" @click="selectView(preset.id)">
          {{ preset.name || '新建视图' }}
          <span v-if="current.id === preset.id" class="view-count">{{ rows.length }}</span>
        </button>
        <button type="button" class="add-view" aria-label="新建视图" title="新建视图" @click="addView">
          <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3 8h10M8 3v10" /></svg>
        </button>
      </div>
      <div class="table-actions">
        <input v-model="current.query" type="search" aria-label="筛选页面名称或标签" placeholder="筛选页面" />
        <button type="button" :aria-expanded="menu === 'sort'" @click="toggleMenu('sort')">排序</button>
        <button type="button" :aria-expanded="menu === 'filter'" @click="toggleMenu('filter')">筛选</button>
        <button type="button" :aria-expanded="menu === 'columns'" @click="toggleMenu('columns')">列</button>
        <button v-if="current.id !== 'all'" type="button" :aria-expanded="menu === 'view'" @click="toggleMenu('view')">管理视图</button>
      </div>
    </div>
    <div v-if="menu" class="index-options">
      <template v-if="menu === 'sort'">
        <label>排序列 <select v-model="current.sort">
          <option v-for="column in columns" :key="column.key" :value="column.key">{{ column.label }}</option>
        </select></label>
        <label>方向 <select v-model="current.descending"><option :value="false">升序</option><option :value="true">降序</option></select></label>
      </template>
      <template v-else-if="menu === 'filter'">
        <label>页面类型 <select v-model="current.kind">
          <option value="all">全部</option><option value="notes">普通页面</option><option value="journals">日志</option>
        </select></label>
        <label>标签 <select v-model="current.tag">
          <option value="">全部标签</option><option v-for="tag in tagOptions" :key="tag" :value="tag">#{{ tag }}</option>
        </select></label>
      </template>
      <template v-else-if="menu === 'columns'">
        <label v-for="column in columns.slice(1)" :key="column.key">
          <input type="checkbox" :checked="!current.hidden.includes(column.key)"
            @change="current.hidden = ($event.target as HTMLInputElement).checked
              ? current.hidden.filter(key => key !== column.key) : [...current.hidden, column.key]" />
          {{ column.label }}
        </label>
      </template>
      <template v-else>
        <label>视图名称 <input ref="viewNameInput" v-model="current.name" maxlength="40" /></label>
        <button type="button" @click="removeView">移除此视图</button>
      </template>
    </div>
    <div class="table-scroll">
      <table aria-label="全部页面">
        <thead>
          <tr>
            <th v-for="column in shownColumns" :key="column.key" scope="col" :class="'col-' + column.key"
              :aria-sort="current.sort === column.key ? (current.descending ? 'descending' : 'ascending') : undefined">
              <button type="button" @click="sortBy(column.key)">
                {{ column.label }}
                <svg v-if="current.sort === column.key" viewBox="0 0 16 16" aria-hidden="true">
                  <path :d="current.descending ? 'M8 3v10m-4-4 4 4 4-4' : 'M8 13V3m-4 4 4-4 4 4'" />
                </svg>
              </button>
            </th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="page in rows" :key="page.id">
            <td v-for="column in shownColumns" :key="column.key" :class="'col-' + column.key">
              <button v-if="column.key === 'title'" type="button" class="page-name" :title="title(page)"
                @click="$event.shiftKey ? emit('preview', page.id) : emit('open', page.id)">{{ title(page) }}</button>
              <template v-else-if="column.key === 'tags'">
                <span v-for="tag in page.tags" :key="tag" class="page-tag">#{{ tag }}</span>
              </template>
              <template v-else-if="column.key === 'backlinks'">{{ page.backlinks }}</template>
              <time v-else :datetime="page[column.key].replace(' ', 'T') + 'Z'">{{ formatDate(page[column.key]) }}</time>
            </td>
          </tr>
          <tr v-if="!rows.length"><td :colspan="shownColumns.length" class="index-empty">没有符合当前筛选的页面</td></tr>
        </tbody>
      </table>
    </div>
  </section>
</template>

<style scoped>
.page-index { min-width: 0; color: #cce5e8; }
.index-header, .index-tools, .view-switcher, .table-actions, .index-options { display: flex; align-items: center; gap: 6px; flex-wrap: wrap; }
.index-header, .index-tools { justify-content: space-between; }
h1 { margin: 0; color: #edf7f8; font-size: 27px; }
.index-header { margin-bottom: 18px; }
button, input, select { font: inherit; color: inherit; border: 1px solid transparent; border-radius: 5px; background: transparent; }
button { cursor: pointer; padding: 5px 8px; }
button:hover, button[aria-expanded="true"], .new-page { background: var(--hover); }
:is(button, input, select):focus-visible { outline: 2px solid var(--accent); outline-offset: -1px; }
input:not([type="checkbox"]), select { padding: 5px 8px; border-color: var(--divider); background: #10343d; }
input::placeholder { color: #a9cbd1; }
.table-actions input { width: 126px; }
.view-switcher, .table-actions, .index-options { font-size: 13px; }
.view-switcher button[aria-pressed="true"] { background: #16434d; color: #edf7f8; border-color: #285360; }
.view-count { padding-inline-start: 4px; color: #a9cbd1; font-variant-numeric: tabular-nums; }
.add-view { display: grid; place-items: center; }
svg { width: 14px; height: 14px; fill: none; stroke: currentColor; stroke-width: 1.4; stroke-linecap: round; stroke-linejoin: round; }
.index-options { gap: 10px; padding: 8px; margin-top: 6px; border: 1px solid var(--divider); border-radius: 5px; }
.index-options label { display: flex; align-items: center; gap: 5px; }
.table-scroll { overflow-x: auto; margin-top: 10px; border: 1px solid var(--divider); border-radius: 6px; }
table { width: 100%; border-collapse: collapse; text-align: left; font-size: 13px; font-variant-numeric: tabular-nums; }
th, td { padding: 7px 10px; border-bottom: 1px solid var(--divider); }
th { background: #10343d; color: #b8d8de; white-space: nowrap; font-weight: 600; }
th button { display: flex; align-items: center; gap: 4px; margin: -4px; padding: 4px; }
td + td, th + th { border-inline-start: 1px solid var(--divider); }
tbody tr:last-child td { border-bottom: 0; }
tbody tr:hover { background: #103840; }
.col-title { min-width: 160px; }
.col-created_at, .col-updated_at { white-space: nowrap; }
.page-name { display: block; padding: 3px 4px; margin: -3px -4px; text-align: left; font-weight: 620; overflow-wrap: anywhere; }
.page-tag { display: inline-block; color: #9cd4db; margin-inline-end: 6px; overflow-wrap: anywhere; }
.index-empty { color: #a9cbd1; padding: 18px 10px; }
</style>
