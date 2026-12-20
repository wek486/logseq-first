<script setup lang="ts">
import { ref, watch } from 'vue'
import { convertFileSrc, invoke } from '@tauri-apps/api/core'
import { requestVideo, requestedVideos, syncState, videoArrived } from './sync'

const props = defineProps<{ path: string; version?: number; graph?: number }>()
const src = ref('')
const missing = ref(false)
const broken = ref(false)
const asked = ref(false)

/** 视频文件直接从附件目录经资源协议播放，支持拖动进度，不整段读入内存。 */
function load() {
  missing.value = false
  broken.value = false
  invoke<string>('video_file', { path: props.path })
    .then(file => {
      src.value = convertFileSrc(file)
      videoArrived(props.path)
    })
    .catch(() => {
      src.value = ''
      missing.value = true
      asked.value = props.graph !== undefined && requestedVideos(props.graph).includes(props.path)
    })
}
function download() {
  asked.value = true
  void requestVideo(props.path)?.catch(() => {})
}
watch(() => [props.path, props.version], load, { immediate: true })
</script>

<template>
  <span v-if="broken" class="note-video missing">视频无法播放，可能是手机不支持这种编码</span>
  <video v-else-if="src" class="note-video" :src="src" controls preload="metadata" playsinline @error="broken = true" />
  <span v-else-if="missing" class="note-video missing">
    <template v-if="asked">{{ syncState.state === 'syncing' ? '视频下载中，可在底部查看进度' : '已加入下载，下次与电脑同步时传到本机' }}</template>
    <template v-else>这段视频还不在手机上 <button type="button" @click="download">下载到本机</button></template>
  </span>
  <span v-else class="note-video loading" aria-hidden="true"></span>
</template>
