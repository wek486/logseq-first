<script setup lang="ts">
import { ref, watch } from 'vue'
import MediaCaption from './media-caption.vue'
import type { ImageAlignment } from './block-markdown'
import { useMediaResize } from './use-media-resize'

const props = defineProps<{
  src?: string
  width: number
  align: ImageAlignment
  addedAt?: string
  caption?: string
  disabled: boolean
  blockDragging: boolean
}>()
const emit = defineEmits<{
  resize: [width: number]
  align: [align: ImageAlignment]
  caption: [text: string]
  copy: []
  remove: []
}>()

const row = ref<HTMLElement>()
const frame = ref<HTMLElement>()
const button = ref<HTMLButtonElement>()
const captionEditor = ref<InstanceType<typeof MediaCaption>>()
const menu = ref(false)
const opensRight = ref(false)
const opensUp = ref(false)
const failed = ref(false)
const { resize, displayWidth, startResize, moveResize, stopResize, nudgeResize } = useMediaResize(
  row, frame, () => props.width, () => props.disabled, (width) => emit('resize', width),
)
const alignments = [
  { value: 'left', label: '左对齐' },
  { value: 'center', label: '居中对齐' },
  { value: 'right', label: '右对齐' },
] as const

watch(() => props.src, () => { failed.value = false })

function showMenu() {
  if (props.disabled) return
  const rect = button.value?.getBoundingClientRect()
  opensRight.value = (rect?.right ?? 0) < 158
  opensUp.value = Boolean(rect && window.innerHeight - rect.bottom < 180 && rect.top > 180)
  menu.value = true
}

function leaveMenu(event: PointerEvent) {
  if (event.pointerType !== 'mouse') return
  const active = document.activeElement
  if (!active?.matches(':focus-visible') || !(event.currentTarget as HTMLElement).contains(active)) menu.value = false
}

function blurMenu(event: FocusEvent) {
  if (event.relatedTarget instanceof Node && (event.currentTarget as HTMLElement).contains(event.relatedTarget)) return
  menu.value = false
}
</script>

<template>
  <span ref="row" class="video-row" :data-align="align">
    <span ref="frame" class="video-frame" :class="{ resizing: resize, 'pointer-blocked': resize || blockDragging }"
      :style="{ width: `${displayWidth}px` }" @click.stop>
      <video class="video-player" :src="src" controls preload="metadata" playsinline
        aria-label="本地视频播放器" @error="failed = true" />
      <span v-if="failed" class="video-error" role="status">无法播放此视频。可尝试 MP4（H.264）或 WebM。</span>
      <span class="video-tools" :class="{ 'menu-open': menu }" @focusout="blurMenu"
        @pointerenter="$event.pointerType === 'mouse' && showMenu()" @pointerleave="leaveMenu"
        @keydown.esc.stop.prevent="menu = false; button?.focus()">
        <button ref="button" type="button" class="video-action" aria-label="视频菜单" title="视频菜单"
          :aria-expanded="menu" :disabled="disabled" @click="showMenu">
          <svg viewBox="0 0 16 16" aria-hidden="true"><circle cx="3" cy="8" r="1"/><circle cx="8" cy="8" r="1"/><circle cx="13" cy="8" r="1"/></svg>
        </button>
        <span v-if="menu" class="video-menu" :class="{ 'opens-right': opensRight, 'opens-up': opensUp }"
          role="group" aria-label="视频操作">
          <button v-for="option in alignments" :key="option.value" type="button" :disabled="disabled"
            :aria-pressed="align === option.value" @click="menu = false; emit('align', option.value)">{{ option.label }}</button>
          <button type="button" :disabled="disabled" @click="menu = false; emit('copy')">复制链接</button>
          <button type="button" :disabled="disabled" @click="menu = false; captionEditor?.editCaption()">
            {{ captionEditor?.visibleCaption ? '编辑说明' : '添加说明' }}
          </button>
          <button type="button" disabled>放大</button>
          <button type="button" class="remove-video" :disabled="disabled"
            @click="menu = false; emit('remove')">删除视频</button>
        </span>
      </span>
      <button type="button" class="video-grip" aria-label="调整视频尺寸" title="拖动调整尺寸" :disabled="disabled"
        @pointerdown="startResize" @pointermove="moveResize" @pointerup="stopResize($event, true)"
        @pointercancel="stopResize($event, false)" @lostpointercapture="stopResize($event, false)"
        @keydown.left.stop.prevent="nudgeResize(-16)" @keydown.down.stop.prevent="nudgeResize(-16)"
        @keydown.right.stop.prevent="nudgeResize(16)" @keydown.up.stop.prevent="nudgeResize(16)">
        <svg viewBox="0 0 16 16" aria-hidden="true"><path d="m4 12 8-8M8 12l4-4"/></svg>
      </button>
    </span>
    <MediaCaption ref="captionEditor" label="视频" :added-at="addedAt" :caption="caption" :align="align"
      :disabled="disabled" @change="emit('caption', $event)" />
  </span>
</template>

<style scoped>
.video-row { display: flex; flex-direction: column; align-items: flex-start; max-width: 100%; }
.video-row[data-align="center"] { align-items: center; }
.video-row[data-align="right"] { align-items: flex-end; }
.video-frame {
  position: relative;
  display: block;
  max-width: 100%;
  aspect-ratio: 16 / 9;
  border-radius: 5px;
  background: #041519;
  color: #edf7f8;
}
.video-player { display: block; width: 100%; height: 100%; border-radius: inherit; object-fit: contain; }
.pointer-blocked .video-player { pointer-events: none; }
.video-error {
  position: absolute;
  inset: 40% 10% auto;
  color: #ffc0ba;
  text-align: center;
  white-space: normal;
  pointer-events: none;
}
button { border: 0; color: inherit; font: inherit; cursor: pointer; }
button:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
button:disabled { opacity: .5; cursor: default; }
.video-tools { position: absolute; z-index: 3; inset: 4px 4px auto auto; }
.video-tools, .video-grip { opacity: 0; }
.video-tools:hover, .video-tools:has(:focus-visible), .video-tools.menu-open,
.video-grip:hover, .video-grip:focus-visible, .resizing .video-grip { opacity: 1; }
.video-action, .video-grip {
  display: grid;
  place-items: center;
  width: 24px;
  height: 24px;
  padding: 0;
  border: 1px solid #63858c;
  border-radius: 5px;
  background: #153f48;
}
.video-action:hover, .video-grip:hover { background: var(--hover); }
.video-action svg { width: 16px; height: 16px; fill: currentColor; }
.video-grip {
  position: absolute;
  z-index: 2;
  inset: auto -6px -7px auto;
  cursor: nwse-resize;
  touch-action: none;
}
.video-grip svg { width: 16px; height: 16px; fill: none; stroke: currentColor; stroke-width: 1.5; }
.video-menu {
  position: absolute;
  inset: 0 100% auto auto;
  display: grid;
  min-width: 136px;
  padding: 4px;
  border-radius: 8px;
  background: #123c46;
  box-shadow: 0 6px 18px #05181d88;
  white-space: nowrap;
}
.video-menu.opens-right { inset-inline: 100% auto; }
.video-menu.opens-up { top: auto; bottom: 0; }
.video-menu button { padding: 6px 9px; border-radius: 4px; background: transparent; text-align: left; }
.video-menu button:hover:not(:disabled), .video-menu button[aria-pressed="true"] { background: var(--hover); }
.remove-video { color: #ffc0ba; }
@media (hover: none) {
  .video-tools, .video-grip { opacity: 1; }
}
</style>
