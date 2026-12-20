// 播放器适配层：把本地 <video>、YouTube 嵌入、B 站嵌入统一成同一套接口。
// 不同平台能力不同（见 Phase 0 能力矩阵），调用方必须先看 capabilities 再决定交互，不能假设都支持。
// 播放进度只在前端流转，不经过 Tauri IPC。

export type PlayerCapabilities = {
  canSeek: boolean
  /** 跳转需要重新加载播放器（B 站），跳转后会从头缓冲。 */
  seekReloads: boolean
  canReadCurrentTime: boolean
  canReadDuration: boolean
  canControlPlayback: boolean
}

export type PlayerEvent =
  | { type: 'ready' }
  | { type: 'time'; currentTime: number }
  | { type: 'duration'; duration: number }
  | { type: 'playing'; playing: boolean }
  | { type: 'title'; title: string }
  | { type: 'error'; message: string }

export interface PlayerAdapter {
  readonly capabilities: PlayerCapabilities
  /** 播放器所在的元素，用于跳转后滚动到可见位置。 */
  readonly element: HTMLElement
  play(): void
  pause(): void
  /** 跳转到指定秒数；play 为 true 时跳转后开始播放。条件不满足时抛出带中文说明的 Error。 */
  seekTo(seconds: number, play?: boolean): void
  getCurrentTime(): number | undefined
  getDuration(): number | undefined
  subscribe(listener: (event: PlayerEvent) => void): () => void
  destroy(): void
}

class Listeners {
  private listeners = new Set<(event: PlayerEvent) => void>()
  add(listener: (event: PlayerEvent) => void) {
    this.listeners.add(listener)
    return () => { this.listeners.delete(listener) }
  }
  emit(event: PlayerEvent) {
    for (const listener of this.listeners) listener(event)
  }
  clear() {
    this.listeners.clear()
  }
}

export class LocalVideoAdapter implements PlayerAdapter {
  readonly capabilities: PlayerCapabilities = {
    canSeek: true, seekReloads: false, canReadCurrentTime: true, canReadDuration: true, canControlPlayback: true,
  }
  private listeners = new Listeners()
  private abort = new AbortController()

  constructor(readonly element: HTMLVideoElement) {
    const options = { signal: this.abort.signal }
    element.addEventListener('loadedmetadata', () => {
      this.listeners.emit({ type: 'ready' })
      const duration = this.getDuration()
      if (duration !== undefined) this.listeners.emit({ type: 'duration', duration })
    }, options)
    element.addEventListener('timeupdate', () => this.listeners.emit({ type: 'time', currentTime: element.currentTime }), options)
    element.addEventListener('play', () => this.listeners.emit({ type: 'playing', playing: true }), options)
    element.addEventListener('pause', () => this.listeners.emit({ type: 'playing', playing: false }), options)
    element.addEventListener('error', () => this.listeners.emit({ type: 'error', message: '无法播放此视频' }), options)
  }

  play() { void this.element.play().catch(() => {}) }
  pause() { this.element.pause() }
  seekTo(seconds: number, play = false) {
    const duration = this.getDuration()
    if (duration === undefined) throw new Error('视频进度还未加载，请稍后再试')
    if (seconds > duration) throw new Error('时间戳超过了视频时长')
    this.element.currentTime = seconds
    if (play) this.play()
  }
  getCurrentTime() { return this.element.readyState ? this.element.currentTime : undefined }
  getDuration() { return Number.isFinite(this.element.duration) ? this.element.duration : undefined }
  subscribe(listener: (event: PlayerEvent) => void) { return this.listeners.add(listener) }
  destroy() {
    this.abort.abort()
    this.listeners.clear()
  }
}

const youtubeOrigins = new Set(['https://www.youtube.com', 'https://www.youtube-nocookie.com'])

type YouTubeInfo = {
  currentTime?: unknown
  duration?: unknown
  playerState?: unknown
  videoData?: { title?: unknown }
}

/**
 * YouTube 嵌入播放器。直接使用 IFrame API 底层的 postMessage 协议（listening / command / infoDelivery），
 * 不把 www.youtube.com/iframe_api 脚本加载进能调用 Tauri 命令的主窗口。
 * 收到的每条消息都校验来源窗口、来源域名和 JSON 结构。
 */
export class YouTubeAdapter implements PlayerAdapter {
  readonly capabilities: PlayerCapabilities = {
    canSeek: true, seekReloads: false, canReadCurrentTime: true, canReadDuration: true, canControlPlayback: true,
  }
  private listeners = new Listeners()
  private abort = new AbortController()
  private ready = false
  private currentTime?: number
  private duration?: number
  private pending: { func: string; args: unknown[] }[] = []
  private handshake?: ReturnType<typeof setInterval>

  constructor(readonly element: HTMLIFrameElement) {
    window.addEventListener('message', (event) => this.receive(event), { signal: this.abort.signal })
    element.addEventListener('load', () => this.listen(), { signal: this.abort.signal })
  }

  private post(message: Record<string, unknown>) {
    const target = this.element.contentWindow
    if (!target) return
    const origin = new URL(this.element.src).origin
    target.postMessage(JSON.stringify({ ...message, id: 1, channel: 'widget' }), origin)
  }

  /** 握手：反复发送 listening，直到播放器回消息，最多 10 秒。 */
  private listen() {
    clearInterval(this.handshake)
    this.ready = false
    let tries = 0
    this.post({ event: 'listening' })
    this.handshake = setInterval(() => {
      if (this.ready || ++tries > 20) clearInterval(this.handshake)
      else this.post({ event: 'listening' })
    }, 500)
  }

  private receive(event: MessageEvent) {
    if (event.source !== this.element.contentWindow || !youtubeOrigins.has(event.origin)) return
    if (typeof event.data !== 'string' || event.data.length > 100_000) return
    let message: unknown
    try {
      message = JSON.parse(event.data)
    } catch {
      return
    }
    if (!message || typeof message !== 'object') return
    const { event: name, info } = message as { event?: unknown; info?: unknown }
    if (name === 'onReady' || name === 'initialDelivery' || name === 'infoDelivery') this.markReady()
    if (name === 'onError') this.listeners.emit({ type: 'error', message: 'YouTube 播放器报错，视频可能不允许嵌入播放' })
    if ((name === 'infoDelivery' || name === 'initialDelivery') && info && typeof info === 'object') {
      this.readInfo(info as YouTubeInfo)
    }
  }

  private markReady() {
    if (this.ready) return
    this.ready = true
    clearInterval(this.handshake)
    this.listeners.emit({ type: 'ready' })
    for (const command of this.pending.splice(0)) this.post({ event: 'command', ...command })
  }

  private readInfo(info: YouTubeInfo) {
    if (typeof info.currentTime === 'number' && Number.isFinite(info.currentTime)) {
      this.currentTime = info.currentTime
      this.listeners.emit({ type: 'time', currentTime: info.currentTime })
    }
    if (typeof info.duration === 'number' && info.duration > 0 && info.duration !== this.duration) {
      this.duration = info.duration
      this.listeners.emit({ type: 'duration', duration: info.duration })
    }
    // playerState：1 播放中，2 暂停，0 结束，3 缓冲，-1 未开始
    if (typeof info.playerState === 'number') {
      this.listeners.emit({ type: 'playing', playing: info.playerState === 1 || info.playerState === 3 })
    }
    const title = info.videoData?.title
    if (typeof title === 'string' && title) this.listeners.emit({ type: 'title', title: title.slice(0, 500) })
  }

  private command(func: string, args: unknown[] = []) {
    if (this.ready) this.post({ event: 'command', func, args })
    else this.pending.push({ func, args })
  }

  play() { this.command('playVideo') }
  pause() { this.command('pauseVideo') }
  seekTo(seconds: number, play = false) {
    if (this.duration !== undefined && seconds > this.duration) throw new Error('时间戳超过了视频时长')
    this.command('seekTo', [seconds, true])
    if (play) this.command('playVideo')
  }
  getCurrentTime() { return this.currentTime }
  getDuration() { return this.duration }
  subscribe(listener: (event: PlayerEvent) => void) { return this.listeners.add(listener) }
  destroy() {
    clearInterval(this.handshake)
    this.abort.abort()
    this.listeners.clear()
    this.pending = []
  }
}

/**
 * B 站官方嵌入播放器。Phase 0 实测它不发送任何跨窗口消息，读不到当前时间和时长，
 * 只能通过重新加载播放器并带上 t 参数来跳转。当前时间交给用户手动输入。
 * 以后的浏览器扩展方案可以另写一个适配器，实现同一个接口。
 */
export class BilibiliAdapter implements PlayerAdapter {
  readonly capabilities: PlayerCapabilities = {
    canSeek: true, seekReloads: true, canReadCurrentTime: false, canReadDuration: false, canControlPlayback: false,
  }
  private listeners = new Listeners()
  /** 最近一次跳转到的时间，作为手动记录时间时的默认值。 */
  lastSeek?: number

  constructor(readonly element: HTMLElement, private reload: (start: number, autoplay: boolean) => void) {}

  play() {}
  pause() {}
  seekTo(seconds: number, play = true) {
    this.lastSeek = seconds
    this.reload(seconds, play)
  }
  getCurrentTime() { return undefined }
  getDuration() { return undefined }
  subscribe(listener: (event: PlayerEvent) => void) { return this.listeners.add(listener) }
  destroy() { this.listeners.clear() }
}

/** 已挂载播放器的登记表，按视频块 ID 查找，供子块时间戳跳转使用。 */
const players = new Map<number, PlayerAdapter>()

export function registerPlayer(key: number, player: PlayerAdapter) {
  players.set(key, player)
  return () => { if (players.get(key) === player) players.delete(key) }
}

export function findPlayer(key: number) {
  return players.get(key)
}
