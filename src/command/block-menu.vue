<script setup lang="ts">
import { computed, nextTick, onMounted, ref } from 'vue'
import { blockColors, noteIcons, reactionIcons } from './note-decor'

const props = defineProps<{ x: number; y: number; multiple: boolean }>()
const emit = defineEmits<{ close: []; action: [type: string, value?: string | number | null] }>()
const submenu = ref('')
const panel = ref<HTMLElement>()
const offset = ref({ left: 0, top: 0 })
const position = computed(() => ({ left: offset.value.left + 'px', top: offset.value.top + 'px' }))

async function place() {
  await nextTick()
  offset.value = {
    left: Math.max(6, Math.min(props.x, innerWidth - (panel.value?.offsetWidth ?? 256) - 6)),
    top: Math.max(6, Math.min(props.y, innerHeight - (panel.value?.offsetHeight ?? 400) - 6)),
  }
}
function toggleMenu(key: string) {
  submenu.value = submenu.value === key ? '' : key
  void place()
}
onMounted(async () => {
  await place()
  panel.value?.focus({ preventScroll: true })
})
</script>

<template>
  <div class="menu-overlay" @pointerdown.self="emit('close')" @keydown.esc.stop="emit('close')">
    <div ref="panel" role="dialog" aria-label="块操作" tabindex="-1" class="block-menu" :style="position">
      <div class="choices" aria-label="块背景颜色">
        <button v-for="color in blockColors" :key="color.id" type="button" class="swatch"
          :style="{ background: color.swatch }" :aria-label="color.label" :title="color.label" @click="emit('action', 'color', color.id)" />
        <button type="button" aria-label="清除背景" title="清除背景" @click="emit('action', 'color', null)">−</button>
      </div>
      <div class="choices" aria-label="块标题级别">
        <button v-for="level in 6" :key="level" type="button" :title="'标题 ' + level" @click="emit('action', 'heading', level)">H{{ level }}</button>
        <button type="button" title="按层级自动设置标题" @click="emit('action', 'heading', 0)">自动</button>
        <button type="button" title="取消标题" @click="emit('action', 'heading', null)">清除</button>
      </div>
      <div class="group">
        <button type="button" :disabled="multiple" @click="emit('action', 'preview')">在侧栏打开</button>
        <button type="button" @click="emit('action', 'comment')">添加评论</button>
        <button type="button" :aria-expanded="submenu === 'reaction'" @click="toggleMenu('reaction')">添加反应</button>
        <div v-if="submenu === 'reaction'" class="choices picker">
          <button v-for="emoji in reactionIcons" :key="emoji" type="button" @click="emit('action', 'reaction', emoji)">{{ emoji }}</button>
        </div>
        <button type="button" :aria-expanded="submenu === 'icon'" @click="toggleMenu('icon')">设置图标</button>
        <div v-if="submenu === 'icon'" class="choices picker">
          <button v-for="emoji in noteIcons" :key="emoji" type="button" @click="emit('action', 'icon', emoji)">{{ emoji }}</button>
          <button type="button" @click="emit('action', 'icon', '')">移除图标</button>
        </div>
      </div>
      <div class="group">
        <button type="button" @click="emit('action', 'reference')">复制块引用</button>
        <button type="button" :aria-expanded="submenu === 'export'" @click="toggleMenu('export')">复制或导出</button>
        <div v-if="submenu === 'export'" class="group nested">
          <button type="button" @click="emit('action', 'copy')">复制 Markdown</button>
          <button type="button" @click="emit('action', 'plain')">复制纯文本</button>
          <button type="button" @click="emit('action', 'export')">下载 Markdown</button>
        </div>
        <button type="button" @click="emit('action', 'cut')">剪切 <kbd>Ctrl + X</kbd></button>
        <button type="button" @click="emit('action', 'delete')">删除选定块 <kbd>Delete</kbd></button>
      </div>
      <div class="group">
        <button type="button" @click="emit('action', 'ai')">AI 梳理 <kbd>Ctrl + Shift + A</kbd></button>
        <button type="button" @click="emit('action', 'card')">制作闪卡</button>
        <button type="button" @click="emit('action', 'numbered')">切换编号列表</button>
        <button type="button" @click="emit('action', 'expand')">展开所有子块 <kbd>Ctrl + ↓</kbd></button>
        <button type="button" @click="emit('action', 'collapse')">折叠所有子块 <kbd>Ctrl + ↑</kbd></button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.menu-overlay { position: fixed; inset: 0; z-index: 30; }
.block-menu { position: fixed; width: min(268px, calc(100vw - 12px)); max-height: calc(100dvh - 12px); overflow: auto;
  color: var(--text); background: var(--content-bg); border: 1px solid var(--divider); border-radius: 8px;
  padding: 6px; box-sizing: border-box; box-shadow: 0 10px 25px #00161b70; outline: none; }
.choices { display: flex; flex-wrap: wrap; align-items: center; gap: 3px; padding: 3px; }
.choices button { flex: 0 0 auto; font-size: 12px; padding: 3px 4px; }
.choices .swatch { width: 19px; height: 19px; margin: 2px 3px; border-radius: 50%; border: 1px solid #ffffff49; }
.group { display: grid; border-top: 1px solid var(--divider); margin-top: 4px; padding-top: 3px; }
button { color: inherit; font: inherit; border: 0; background: none; padding: 4px 7px; border-radius: 4px; cursor: pointer; }
.group > button { display: flex; justify-content: space-between; text-align: left; }
button:hover, button[aria-expanded="true"] { background: var(--hover); }
button:focus-visible { outline: 2px solid var(--accent); outline-offset: -1px; }
button:disabled { opacity: .45; cursor: default; }
kbd { font: inherit; font-size: 11px; opacity: .8; }
.nested, .picker { padding-inline-start: 11px; }
</style>
