// 在线视频来源：解析笔记里的 {{video …}} 写法、识别粘贴的网页链接、生成嵌入和外部打开地址。
// 笔记里不直接存 URL，是因为 GFM 会把 {{video https://…}} 自动识别成链接，把文本节点拆开导致解析失败。

export type VideoPlatform = 'bilibili' | 'youtube' | 'local'
export type OnlineVideo = { platform: 'bilibili' | 'youtube'; id: string; part: number }

/** {{video …}} 里允许的在线视频写法，供 block-markdown 拼进总的视频正则。 */
export const onlineVideoPattern = String.raw`bilibili:(?:BV[0-9A-Za-z]{10}|av[1-9]\d{0,11})(?:\?p=[1-9]\d{0,3})?|youtube:[A-Za-z0-9_-]{11}`

export function parseOnlineVideo(path: string): OnlineVideo | undefined {
  const bilibili = path.match(/^bilibili:(BV[0-9A-Za-z]{10}|av[1-9]\d{0,11})(?:\?p=([1-9]\d{0,3}))?$/)
  if (bilibili) return { platform: 'bilibili', id: bilibili[1], part: Number(bilibili[2] ?? 1) }
  const youtube = path.match(/^youtube:([A-Za-z0-9_-]{11})$/)
  if (youtube) return { platform: 'youtube', id: youtube[1], part: 1 }
}

export function onlineVideoPath({ platform, id, part }: OnlineVideo) {
  return platform === 'bilibili' && part > 1 ? `bilibili:${id}?p=${part}` : `${platform}:${id}`
}

function startParameter(value: string | null) {
  const match = value?.match(/^(?:(\d+)h)?(?:(\d+)m)?(?:(\d+)s?)?$/)
  if (!value || !match) return
  const seconds = Number(match[1] ?? 0) * 3600 + Number(match[2] ?? 0) * 60 + Number(match[3] ?? 0)
  return seconds > 0 ? seconds : undefined
}

/**
 * 把 B 站或 YouTube 的网页链接转换成笔记写法。只接受 http(s) 和这两个平台的域名，
 * ID 用严格正则校验后才会被拼进嵌入地址。b23.tv 短链需要联网解析跳转，暂不支持。
 */
export function onlineVideoFromUrl(text: string): { path: string; video: OnlineVideo; start?: number } | undefined {
  let url: URL
  try {
    url = new URL(text.trim())
  } catch {
    return
  }
  if (url.protocol !== 'https:' && url.protocol !== 'http:') return
  const host = url.hostname.toLowerCase().replace(/^(?:www|m)\./, '')
  let video: OnlineVideo | undefined
  if (host === 'bilibili.com') {
    const match = url.pathname.match(/^\/video\/(BV[0-9A-Za-z]{10}|av[1-9]\d{0,11})\/?$/i)
    if (match) {
      const id = /^bv/i.test(match[1]) ? 'BV' + match[1].slice(2) : match[1].toLowerCase()
      const part = Number(url.searchParams.get('p') ?? 1)
      video = { platform: 'bilibili', id, part: Number.isSafeInteger(part) && part >= 1 && part < 10000 ? part : 1 }
    }
  } else if (host === 'youtube.com' || host === 'youtube-nocookie.com' || host === 'youtu.be') {
    const id = host === 'youtu.be'
      ? url.pathname.slice(1)
      : url.pathname === '/watch' ? url.searchParams.get('v') ?? ''
        : url.pathname.match(/^\/(?:shorts|embed|live)\/([^/]+)\/?$/)?.[1] ?? ''
    if (/^[A-Za-z0-9_-]{11}$/.test(id)) video = { platform: 'youtube', id, part: 1 }
  }
  if (!video) return
  return { path: onlineVideoPath(video), video, start: startParameter(url.searchParams.get('t')) }
}

export type EmbedOptions = { origin: string; start?: number; autoplay?: boolean }

/** 嵌入播放器地址。B 站跳转只能靠重新加载并带上 t 参数（Phase 0 实测）。 */
export function onlineVideoEmbed(video: OnlineVideo, { origin, start, autoplay = false }: EmbedOptions) {
  const seconds = start === undefined ? 0 : Math.max(0, Math.floor(start))
  if (video.platform === 'bilibili') {
    // high_quality=1：登录 B 站后嵌入播放器才允许切到更高清晰度
    const params = new URLSearchParams({
      isOutside: 'true', p: String(video.part), danmaku: '0', high_quality: '1', autoplay: autoplay ? '1' : '0',
    })
    if (video.id.startsWith('BV')) params.set('bvid', video.id)
    else params.set('aid', video.id.slice(2))
    if (seconds) params.set('t', String(seconds))
    return `https://player.bilibili.com/player.html?${params}`
  }
  const params = new URLSearchParams({ enablejsapi: '1', rel: '0', playsinline: '1', origin })
  if (seconds) params.set('start', String(seconds))
  if (autoplay) params.set('autoplay', '1')
  return `https://www.youtube.com/embed/${video.id}?${params}`
}

/** 在浏览器中打开的视频网页地址，可带时间点。 */
export function onlineVideoPage(video: OnlineVideo, start?: number) {
  const seconds = start === undefined ? 0 : Math.max(0, Math.floor(start))
  if (video.platform === 'bilibili') {
    const params = new URLSearchParams()
    if (video.part > 1) params.set('p', String(video.part))
    if (seconds) params.set('t', String(seconds))
    return `https://www.bilibili.com/video/${video.id}/${params.size ? `?${params}` : ''}`
  }
  return `https://www.youtube.com/watch?v=${video.id}${seconds ? `&t=${seconds}s` : ''}`
}

export function videoPlatformLabel(platform: VideoPlatform) {
  return { bilibili: 'B站视频', youtube: 'YouTube 视频', local: '本地视频' }[platform]
}

/** 视频块下面的一条时间点笔记（全屏播放时右侧笔记栏用）。 */
export type VideoNote = { id: number; start: number; end?: number; text: string }
