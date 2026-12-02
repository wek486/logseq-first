<script setup lang="ts">
import { ref } from 'vue'
import MediaCaption from './media-caption.vue'
import { useMediaResize } from './use-media-resize'

const props = defineProps<{
  src?: string
  alt: string
  width?: number
  addedAt?: string
  caption?: string
  align: 'left' | 'center' | 'right'
  disabled: boolean
}>()
const emit = defineEmits<{
  preview: []
  resize: [width: number]
  align: [alignment: typeof props.align]
  caption: [text: string]
  copy: []
  remove: []
}>()

const row = ref<HTMLElement>()
const frame = ref<HTMLElement>()
const menuButton = ref<HTMLButtonElement>()
const menuOpen = ref(false)
const menuFromStart = ref(false)
const menuAbove = ref(false)
const captionEditor = ref<InstanceType<typeof MediaCaption>>()
const { resize, displayWidth, startResize, moveResize, stopResize, nudgeResize } = useMediaResize(
  row, frame, () => props.width, () => props.disabled, (width) => emit('resize', width),
)
const alignments = [
  { value: 'left', label: '左对齐' },
  { value: 'center', label: '居中对齐' },
  { value: 'right', label: '右对齐' },
] as const

function openMenu() {
  if (props.disabled) return
  const rect = menuButton.value?.getBoundingClientRect()
  menuFromStart.value = (rect?.right ?? 0) < 176
  menuAbove.value = Boolean(rect && window.innerHeight - rect.bottom < 164 && rect.top > 164)
  menuOpen.value = true
}

function leaveMenu(event: PointerEvent) {
  if (event.pointerType !== 'mouse') return
  const active = document.activeElement
  if (!active?.matches(':focus-visible') || !(event.currentTarget as HTMLElement).contains(active)) {
    menuOpen.value = false
  }
}

function toggleMenu(event: MouseEvent) {
  if (menuOpen.value && event.detail === 0) closeMenu()
  else openMenu()
}

function closeMenu(event?: FocusEvent) {
  if (event?.relatedTarget instanceof Node && (event.currentTarget as HTMLElement).contains(event.relatedTarget)) return
  menuOpen.value = false
}

function editCaption() {
  closeMenu()
  void captionEditor.value?.editCaption()
}
</script>

<template>
  <span ref="row" class="picture-row" :data-align="align">
    <span ref="frame" class="picture-frame" :class="{ resizing: resize }" @click.stop.prevent
      :style="{ width: displayWidth ? `${displayWidth}px` : undefined }">
      <button type="button" class="picture-open" :disabled="disabled || !src"
        :aria-label="alt ? `查看图片：${alt}` : '查看图片'" @click="emit('preview')">
        <img :src="src" :alt="alt" decoding="async" :draggable="false" />
      </button>
      <span class="picture-tools" :class="{ 'menu-open': menuOpen }" @focusout="closeMenu"
        @pointerenter="$event.pointerType === 'mouse' && openMenu()" @pointerleave="leaveMenu"
        @keydown.esc.stop.prevent="closeMenu(); menuButton?.focus()">
        <button ref="menuButton" type="button" class="picture-tool" title="图片菜单"
          aria-label="图片菜单" :aria-expanded="menuOpen" :disabled="disabled" @click="toggleMenu">
          <svg viewBox="0 0 16 16" aria-hidden="true"><circle cx="3" cy="8" r="1"/><circle cx="8" cy="8" r="1"/><circle cx="13" cy="8" r="1"/></svg>
        </button>
        <span v-if="menuOpen" class="picture-menu" :class="{ 'opens-right': menuFromStart, 'opens-up': menuAbove }"
          role="group" aria-label="图片操作">
          <button v-for="option in alignments" :key="option.value" type="button"
            :aria-pressed="align === option.value" :disabled="disabled"
            @click="closeMenu(); emit('align', option.value)">{{ option.label }}</button>
          <button type="button" :disabled="disabled || !src" @click="closeMenu(); emit('copy')">复制图片</button>
          <button type="button" :disabled="disabled" @click="editCaption">{{ captionEditor?.visibleCaption ? '编辑说明' : '添加说明' }}</button>
          <button type="button" class="remove-image" :disabled="disabled"
            @click="closeMenu(); emit('remove')">删除图片</button>
        </span>
      </span>
      <button type="button" class="picture-resize" aria-label="调整图片尺寸" title="拖动调整尺寸"
        :disabled="disabled || !src"
        @pointerdown="startResize" @pointermove="moveResize"
        @pointerup="stopResize($event, true)" @pointercancel="stopResize($event, false)"
        @lostpointercapture="stopResize($event, false)"
        @keydown.left.stop.prevent="nudgeResize(-16)" @keydown.down.stop.prevent="nudgeResize(-16)"
        @keydown.right.stop.prevent="nudgeResize(16)" @keydown.up.stop.prevent="nudgeResize(16)">
        <svg viewBox="0 0 16 16" aria-hidden="true"><path d="m4 12 8-8M8 12l4-4" /></svg>
      </button>
    </span>
    <MediaCaption ref="captionEditor" label="图片" :added-at="addedAt" :caption="caption"
      :align="align" :disabled="disabled" @change="emit('caption', $event)" />
  </span>
</template>

<style scoped>
.picture-row { display: flex; flex-direction: column; align-items: flex-start; max-width: 100%; }
.picture-row[data-align="center"] { align-items: center; }
.picture-row[data-align="right"] { align-items: flex-end; }
.picture-frame {
  position: relative;
  display: inline-block;
  max-width: 100%;
  min-width: min(40px, 100%);
  border-radius: 5px;
  color: #edf7f8;
}
button { font: inherit; color: inherit; border: 0; cursor: pointer; }
button:disabled { cursor: default; }
button:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
.picture-open { display: block; width: 100%; padding: 0; border-radius: inherit; background: transparent; cursor: zoom-in; }
.picture-open img { display: block; width: 100%; height: auto; border-radius: inherit; }
.picture-tools { position: absolute; z-index: 3; inset: 4px 4px auto auto; }
.picture-tool, .picture-resize {
  display: grid;
  place-items: center;
  width: 24px;
  height: 24px;
  padding: 0;
  border: 1px solid #63858c;
  border-radius: 5px;
  background: #153f48;
}
.picture-tools, .picture-resize { opacity: 0; }
.picture-tools:hover, .picture-tools:has(:focus-visible), .picture-tools.menu-open,
.picture-resize:hover, .picture-resize:focus-visible, .resizing .picture-resize {
  opacity: 1;
}
.picture-tool:hover, .picture-resize:hover { background: var(--hover); }
.picture-tool svg { width: 16px; height: 16px; fill: currentColor; }
.picture-resize {
  position: absolute;
  z-index: 2;
  inset: auto 3px 3px auto;
  cursor: nwse-resize;
  touch-action: none;
  user-select: none;
}
.picture-resize svg { width: 16px; height: 16px; fill: none; stroke: currentColor; stroke-width: 1.5; }
.picture-menu {
  position: absolute;
  inset: 0 100% auto auto;
  min-width: 136px;
  display: grid;
  padding: 4px;
  border-radius: 8px;
  background: #123c46;
  box-shadow: 0 6px 18px #05181d88;
  white-space: nowrap;
}
.picture-menu.opens-right { right: auto; left: 100%; }
.picture-menu.opens-up { top: auto; bottom: 0; }
.picture-menu button { padding: 6px 9px; text-align: left; border-radius: 4px; background: transparent; }
.picture-menu button:hover, .picture-menu button[aria-pressed="true"] { background: var(--hover); }
.picture-menu .remove-image { color: #ffc0ba; border-top: 1px solid var(--divider); }
@media (hover: none) {
  .picture-tools, .picture-resize { opacity: 1; }
}
</style>
