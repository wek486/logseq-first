<script setup lang="ts">
import { invoke } from '@tauri-apps/api/core'
import { nextTick, onBeforeUnmount, ref } from 'vue'
import { formatTimestamp } from './timestamp'

const props = defineProps<{ native?: boolean }>()
const emit = defineEmits<{ note: [seconds: number, body: string]; error: [message: string] }>()
const dialog = ref<HTMLDialogElement>()
const preview = ref('')
const caption = ref('')
const stamp = ref(0)
const busy = ref(false)
const error = ref('')
let frame: Blob | undefined
let disposed = false

async function localFrame(video: HTMLVideoElement) {
  if (!video.videoWidth || video.readyState < 2) throw new Error('请等待视频画面加载')
  video.pause()
  const canvas = document.createElement('canvas')
  canvas.width = video.videoWidth
  canvas.height = video.videoHeight
  const context = canvas.getContext('2d')
  if (!context) throw new Error('无法创建截图')
  context.drawImage(video, 0, 0)
  return new Promise<Blob>((resolve,reject) => canvas.toBlob(blob => blob ? resolve(blob) : reject(new Error('截图失败')), 'image/png'))
}

async function capture(at: number, video?: HTMLElement) {
  if (busy.value || preview.value) return
  busy.value = true
  error.value = ''
  try {
    if (props.native) {
      frame = new Blob([await invoke<ArrayBuffer>('capture_video_frame')], { type: 'image/png' })
      if (disposed) return
      await invoke('set_video_view_visible', { visible: false })
    } else {
      if (!(video instanceof HTMLVideoElement)) throw new Error('请先打开视频')
      at = video.currentTime
      frame = await localFrame(video)
    }
    if (disposed) return
    stamp.value = Math.floor(at)
    preview.value = URL.createObjectURL(frame)
    await nextTick()
    dialog.value?.showModal()
  } catch (e) {
    close()
    emit('error', '无法截图，' + String(e))
  } finally { busy.value = false }
}
function close() {
  dialog.value?.close()
  if (preview.value) URL.revokeObjectURL(preview.value)
  preview.value = caption.value = ''
  frame = undefined
  if (props.native && !disposed) void invoke('set_video_view_visible', { visible: true }).catch(e => emit('error',String(e)))
}
async function save() {
  if (!frame || busy.value) return
  busy.value = true
  try {
    const path = await invoke<string>('save_asset', await frame.arrayBuffer())
    if (disposed) return
    emit('note', stamp.value, (caption.value.trim() || '视频截图') + ' ![](' + path + ')')
    close()
  } catch (e) { error.value = String(e) }
  finally { busy.value = false }
}
onBeforeUnmount(() => { disposed = true; close() })
defineExpose({ capture, busy })
</script>

<template>
  <dialog ref="dialog" aria-label="截图笔记" @keydown.stop @cancel.prevent="!busy && close()">
    <form @submit.prevent="save">
      <strong>截图笔记 · {{ formatTimestamp(stamp) }}</strong>
      <img v-if="preview" :src="preview" alt="即将写入笔记的画面" />
      <input v-model="caption" autofocus placeholder="补充说明（可选）" aria-label="截图说明" />
      <p v-if="error" role="alert">{{ error }}</p>
      <footer>
        <button type="button" :disabled="busy" @click="close">取消</button>
        <button :disabled="busy">{{ busy ? '保存中…' : '保存到原笔记' }}</button>
      </footer>
    </form>
  </dialog>
</template>

<style scoped>
dialog { color:var(--text,#d1e6ea); background:var(--content-bg,#082e37); width:min(640px,80vw); border:1px solid var(--divider,#33636e); padding:18px; border-radius:10px; font-size:14px; }
dialog::backdrop { background:#071c24bc; }
img { display:block; width:100%; max-height:52vh; object-fit:contain; margin:12px 0; }
input,button { font:inherit; color:inherit; background:var(--left-bg,#103b45); padding:7px 10px; border:1px solid var(--divider,#33636e); border-radius:5px; }
input { width:100%; box-sizing:border-box; }
button { cursor:pointer; }
footer { display:flex; justify-content:flex-end; gap:8px; margin-top:12px; }
</style>
