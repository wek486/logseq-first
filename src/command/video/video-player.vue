<script setup lang="ts">
import { listen } from '@tauri-apps/api/event'
import { invoke } from '@tauri-apps/api/core'
import { progressWriter } from './study'
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, shallowRef, watch } from 'vue'
import { BilibiliAdapter, LocalVideoAdapter, registerPlayer, YouTubeAdapter, type PlayerAdapter } from './player-adapter'
import { onlineVideoEmbed, type OnlineVideo } from './video-source'

// 统一的视频播放器：本地视频用 <video>，YouTube / B 站用官方嵌入 iframe，并创建对应的适配器。
// playerKey 是所在视频块的 ID，登记后子块里的时间戳可以通过它控制这个播放器。
// plain：手机从资源协议直接播放，不带 crossorigin（只有电脑截帧需要）。
const props = defineProps<{ src?: string; online?: OnlineVideo; playerKey?: number; graphId?: number; videoId?: number; start?: number; plain?: boolean }>()
const emit = defineEmits<{ error: [message: string]; ended: []; sample: [seconds: number, duration?: number] }>()
let persist: ReturnType<typeof progressWriter> | undefined
let started = false

const host = ref<HTMLElement>()
const video = ref<HTMLVideoElement>()
const frame = ref<HTMLIFrameElement>()
const player = shallowRef<PlayerAdapter>()
const state = reactive<{ ready: boolean; currentTime?: number; duration?: number; playing: boolean; title?: string }>({
  ready: false, playing: false,
})
// B 站只能靠重新加载跳转：reloadStart 变化时重建 iframe。
const reload = reactive({ start: undefined as number | undefined, autoplay: false, count: 0 })
const embedSrc = computed(() => props.online && onlineVideoEmbed(props.online, {
  origin: window.location.origin, start: reload.start, autoplay: reload.autoplay,
}))
let unregister: (() => void) | undefined
let unsubscribe: (() => void) | undefined

function attach() {
  detach()
  const online = props.online
  let adapter: PlayerAdapter | undefined
  if (!online && video.value) adapter = new LocalVideoAdapter(video.value)
  else if (online?.platform === 'youtube' && frame.value) adapter = new YouTubeAdapter(frame.value)
  else if (online?.platform === 'bilibili' && host.value) {
    adapter = new BilibiliAdapter(host.value, (start, autoplay) => {
      reload.start = start
      reload.autoplay = autoplay
      reload.count++
    })
  }
  if (!adapter) return
  player.value = adapter
  const graph = props.graphId
  if (graph && props.videoId) persist = progressWriter(graph, props.videoId, e => emit('error', e))
  else if (graph && props.playerKey && adapter.capabilities.canReadCurrentTime) {
    void invoke<{ id: number } | null>('get_block_video', { blockId: props.playerKey }).then(resource => {
      if (resource && adapter === player.value) persist = progressWriter(graph, resource.id, e => emit('error', e))
    }).catch(e => emit('error', String(e)))
  }
  const resume = () => {
    if (started || props.start === undefined) return
    started = true
    try { adapter.seekTo(props.start, true) } catch (e) { emit('error', String(e)) }
  }
  unsubscribe = adapter.subscribe((event) => {
    if (event.type === 'ready') { state.ready = true; resume() }
    else if (event.type === 'time') {
      state.currentTime = event.currentTime
      emit('sample', event.currentTime, state.duration)
      persist?.(event.currentTime, state.duration)
    }
    else if (event.type === 'duration') state.duration = event.duration
    else if (event.type === 'playing') {
      if (!event.playing && state.playing) persist?.(state.currentTime ?? 0, state.duration, true)
      state.playing = event.playing
    }
    else if (event.type === 'title') state.title = event.title
    else emit('error', event.message)
  })
  if (adapter.getDuration() !== undefined) resume()
  if (props.playerKey !== undefined) unregister = registerPlayer(props.playerKey, adapter)
}

function detach() {
  persist?.(state.currentTime ?? 0, state.duration, true)
  persist = undefined
  started = false
  unsubscribe?.()
  unregister?.()
  player.value?.destroy()
  unsubscribe = unregister = player.value = undefined
  Object.assign(state, { ready: false, currentTime: undefined, duration: undefined, playing: false, title: undefined })
}

// 在独立登录窗口里登录 B 站或 YouTube 后，重新加载播放器让它带上新的登录状态。
let stopLoginListener: (() => void) | undefined
let unmounted = false
async function reloadAfterLogin() {
  reload.autoplay = false
  reload.count++
  await nextTick()
  attach()
}

onMounted(() => {
  attach()
  void listen<string>('site-login-closed', ({ payload }) => {
    if (payload === props.online?.platform) void reloadAfterLogin()
  }).then((stop) => {
    if (unmounted) stop()
    else stopLoginListener = stop
  }).catch(() => {})
})
onBeforeUnmount(() => {
  unmounted = true
  stopLoginListener?.()
  detach()
})
watch(() => [props.src, props.online?.platform, props.online?.id, props.online?.part, props.playerKey], () => {
  reload.start = undefined
  reload.autoplay = false
  // 等新的 <video> / <iframe> 渲染完再创建适配器
  queueMicrotask(attach)
}, { flush: 'post' })

defineExpose({ player, state })
</script>

<template>
  <span ref="host" class="video-player-host">
    <video v-if="!online" ref="video" class="video-player-media" :crossorigin="plain ? undefined : 'anonymous'" :src="src" controls preload="metadata" playsinline @ended="emit('ended')"
      aria-label="本地视频播放器" @error="emit('error', '无法播放此视频。可尝试 MP4（H.264）或 WebM。')" />
    <iframe v-else :key="`${online.platform}:${online.id}:${online.part}:${reload.count}`" ref="frame"
      class="video-player-media" :src="embedSrc" :title="online.platform === 'bilibili' ? 'B站视频播放器' : 'YouTube 视频播放器'"
      allow="autoplay; encrypted-media; fullscreen; picture-in-picture" allowfullscreen
      referrerpolicy="strict-origin-when-cross-origin"
      sandbox="allow-scripts allow-same-origin allow-presentation" />
  </span>
</template>

<style scoped>
.video-player-host { display: block; width: 100%; height: 100%; border-radius: inherit; }
.video-player-media {
  display: block;
  width: 100%;
  height: 100%;
  border: 0;
  border-radius: inherit;
  object-fit: contain;
  background: #041519;
}
</style>
