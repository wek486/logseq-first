import { invoke } from '@tauri-apps/api/core'
import { onlineVideoFromUrl, onlineVideoPath, type VideoPlatform } from './video-source'
import { toMilliseconds } from './timestamp'

export type Lesson = { title: string; block_id?: number; video_id?: number; path?: string; file?: File }
export type Course = { id: number; name: string; lessons: Lesson[] }
export type Clip = {
  id: number; block_id: number; page_id: number; page: string; platform: VideoPlatform; external_id: string
  part: number; title: string | null; duration: number; progress: number; last: string | null
  done: string | null; later: boolean; notes: number; cards: number; watched: number
}
export type Library = { courses: Course[]; videos: Clip[]; goal: number }
export type Line = { root: number; id: number; content: string; start: number | null; card: boolean }
export const keyOf = (v: Clip) => v.id + '/' + v.block_id
export const matches = (l: Lesson, v: Clip) => l.video_id === v.id && l.block_id === v.block_id
export function parseLessons(text: string, end?: number): Lesson[] {
  const urls = text.split(/\r?\n/).map(s => s.trim()).filter(Boolean)
  if (!urls.length) throw new Error('请粘贴视频链接')
  return urls.flatMap(url => {
    const source = onlineVideoFromUrl(url)
    if (!source) throw new Error('无法识别链接，请使用 B 站或 YouTube 的完整视频地址')
    const video = source.video
    const last = end ?? video.part
    if (end !== undefined && (urls.length !== 1 || video.platform !== 'bilibili' ||
        !Number.isInteger(last) || last < video.part || last > 9999 || last - video.part >= 1000))
      throw new Error('批量分 P 需要单个 B 站链接，结束 P 不能小于起始 P，每次最多 1000 集')
    return Array.from({ length: last - video.part + 1 }, (_, i) => {
      const part = video.part + i
      return { path: onlineVideoPath({ ...video, part }), title: video.platform === 'bilibili' ? video.id + ' · P' + part : video.id }
    })
  })
}

// Only write samples from an active player. Metadata loading often reports zero.
export function progressWriter(graphId: number, videoId: number, report: (e: string) => void) {
  let last = -1, written = 0, duration = 0, previous = -1, sampledAt = 0, watchedMs = 0
  return (seconds: number, length?: number | null, flush = false) => {
    if (!Number.isFinite(seconds) || seconds <= 0) return
    const positionMs = toMilliseconds(seconds)
    const now = Date.now()
    const elapsed = now - sampledAt
    const delta = positionMs - previous
    // Exclude pauses, long gaps and seeks. Count elapsed time at 0.5–2.5× speed.
    if (previous >= 0 && elapsed > 0 && elapsed <= 3000 && delta >= elapsed * .35 && delta <= elapsed * 2.75)
      watchedMs += elapsed
    previous = positionMs
    sampledAt = now
    if (positionMs === last || (!flush && last >= 0 && now - written < 5000)) return
    last = positionMs
    written = now
    const ms = length && Number.isFinite(length) ? toMilliseconds(length) : 0
    void invoke('save_video_progress', { graphId, videoId, positionMs, watchedMs, durationMs: ms > 0 && ms !== duration ? ms : null })
      .catch(e => { last = -1; duration = 0; report('播放进度保存失败，' + String(e)) })
    if (ms > 0) duration = ms
    watchedMs = 0
  }
}
