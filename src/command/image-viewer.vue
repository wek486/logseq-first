<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'

const props = defineProps<{ images: { src: string; alt: string }[]; startIndex: number }>()
const emit = defineEmits<{ close: [] }>()
const dialog = ref<HTMLDialogElement>()
const stage = ref<HTMLElement>()
const picture = ref<HTMLImageElement>()
const index = ref(props.startIndex)
const loadedWidth = ref(0)
const zoomWidth = ref<number>()
const active = computed(() => props.images[index.value])

function fit() {
  zoomWidth.value = undefined
  stage.value?.scrollTo(0, 0)
}

function navigate(direction: number) {
  if (props.images.length < 2) return
  index.value = (index.value + direction + props.images.length) % props.images.length
  loadedWidth.value = 0
  fit()
}

function toggleZoom() {
  if (zoomWidth.value) {
    fit()
    return
  }
  const width = picture.value?.getBoundingClientRect().width ?? 0
  if (width && loadedWidth.value) {
    zoomWidth.value = Math.round(loadedWidth.value > width * 1.05 ? loadedWidth.value : width * 2)
  }
}

onMounted(() => dialog.value?.showModal())
</script>

<template>
  <dialog ref="dialog" class="image-viewer" aria-label="图片预览"
    @close="emit('close')" @keydown.left.stop.prevent="navigate(-1)" @keydown.right.stop.prevent="navigate(1)">
    <div ref="stage" class="viewer-stage" @click.self="dialog?.close()">
      <img v-if="active" :key="index" ref="picture" class="viewer-image" :src="active.src" :alt="active.alt"
        :class="{ fitted: !zoomWidth }" :style="{ width: zoomWidth ? `${zoomWidth}px` : undefined }"
        :draggable="false" @load="loadedWidth = picture?.naturalWidth ?? 0" />
    </div>
    <span class="viewer-count" aria-live="polite">{{ index + 1 }} / {{ images.length }}</span>
    <div class="viewer-tools">
      <button type="button" :aria-label="zoomWidth ? '适应窗口' : '放大'" :aria-pressed="Boolean(zoomWidth)"
        :title="zoomWidth ? '适应窗口' : '放大'" :disabled="!loadedWidth" @click="toggleZoom">
        <svg viewBox="0 0 24 24" aria-hidden="true">
          <circle cx="10" cy="10" r="5.5" /><path d="m14 14 5 5M7.5 10h5" /><path v-if="!zoomWidth" d="M10 7.5v5" />
        </svg>
      </button>
      <button type="button" aria-label="关闭图片预览" title="关闭" autofocus @click="dialog?.close()">
        <svg viewBox="0 0 24 24" aria-hidden="true"><path d="m6 6 12 12M18 6 6 18" /></svg>
      </button>
    </div>
    <template v-if="images.length > 1">
      <button type="button" class="viewer-step viewer-previous" aria-label="上一张图片" title="上一张" @click="navigate(-1)">
        <svg viewBox="0 0 24 24" aria-hidden="true"><path d="m15 4-8 8 8 8" /></svg>
      </button>
      <button type="button" class="viewer-step viewer-next" aria-label="下一张图片" title="下一张" @click="navigate(1)">
        <svg viewBox="0 0 24 24" aria-hidden="true"><path d="m9 4 8 8-8 8" /></svg>
      </button>
    </template>
  </dialog>
</template>

<style scoped>
.image-viewer {
  position: fixed;
  inset: 0;
  box-sizing: border-box;
  width: 100vw;
  height: 100dvh;
  max-width: none;
  max-height: none;
  margin: 0;
  padding: 0;
  border: 0;
  background: transparent;
  color: #edf7f8;
  overflow: hidden;
}
.image-viewer::backdrop { background: #031015e8; }
.viewer-stage { display: flex; width: 100%; height: 100%; overflow: auto; }
.viewer-image { display: block; flex: none; height: auto; margin: auto; }
.viewer-image.fitted { max-width: 100%; max-height: 100%; object-fit: contain; }
.viewer-tools, .viewer-count, .viewer-step { position: absolute; }
.viewer-tools { top: 14px; right: 16px; display: flex; gap: 6px; }
.viewer-count {
  top: 19px;
  left: 18px;
  padding: 4px 8px;
  border-radius: 5px;
  background: #0b202ac9;
  font-size: .86rem;
  font-variant-numeric: tabular-nums;
}
button {
  display: grid;
  place-items: center;
  width: 36px;
  height: 36px;
  padding: 0;
  border: 0;
  border-radius: 7px;
  background: #0b202ac9;
  color: inherit;
  cursor: pointer;
}
button:hover { background: #245362; }
button:focus-visible { outline: 2px solid #91d5e4; outline-offset: 2px; }
button:disabled { opacity: .55; cursor: default; }
svg { width: 22px; height: 22px; fill: none; stroke: currentColor; stroke-width: 1.8; stroke-linecap: round; stroke-linejoin: round; }
.viewer-step { top: 50%; transform: translateY(-50%); width: 40px; height: 48px; }
.viewer-step svg { width: 25px; height: 25px; stroke-width: 2; }
.viewer-previous { left: 12px; }
.viewer-next { right: 12px; }
</style>
