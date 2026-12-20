import { describe, expect, it } from 'vitest'
import { onlineVideoEmbed, onlineVideoFromUrl, onlineVideoPage, parseOnlineVideo } from './video-source'

describe('onlineVideoFromUrl', () => {
  it('recognises bilibili links and keeps parts apart', () => {
    expect(onlineVideoFromUrl('https://www.bilibili.com/video/BV1sFUtzoErg/?spm_id_from=333.1007')?.path).toBe('bilibili:BV1sFUtzoErg')
    expect(onlineVideoFromUrl('https://www.bilibili.com/video/BV1sFUtzoErg?p=3&t=90')).toMatchObject({
      path: 'bilibili:BV1sFUtzoErg?p=3', start: 90, video: { platform: 'bilibili', part: 3 },
    })
    expect(onlineVideoFromUrl('https://m.bilibili.com/video/av170001')?.path).toBe('bilibili:av170001')
    expect(onlineVideoFromUrl('https://www.bilibili.com/video/BV1sFUtzoErg?p=1')?.path).toBe('bilibili:BV1sFUtzoErg')
  })

  it('recognises youtube links', () => {
    expect(onlineVideoFromUrl('https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=1m5s')).toMatchObject({
      path: 'youtube:dQw4w9WgXcQ', start: 65,
    })
    expect(onlineVideoFromUrl('https://youtu.be/dQw4w9WgXcQ?si=abc')?.path).toBe('youtube:dQw4w9WgXcQ')
    expect(onlineVideoFromUrl('https://youtube.com/shorts/dQw4w9WgXcQ')?.path).toBe('youtube:dQw4w9WgXcQ')
  })

  it('rejects other protocols, hosts and malformed ids', () => {
    expect(onlineVideoFromUrl('javascript:alert(1)')).toBeUndefined()
    expect(onlineVideoFromUrl('https://evil.com/video/BV1sFUtzoErg')).toBeUndefined()
    expect(onlineVideoFromUrl('https://bilibili.com.evil.com/video/BV1sFUtzoErg')).toBeUndefined()
    expect(onlineVideoFromUrl('https://www.youtube.com/watch?v=short')).toBeUndefined()
    expect(onlineVideoFromUrl('https://www.youtube.com/watch?v=dQw4w9WgXcQ"><script>')).toBeUndefined()
    expect(onlineVideoFromUrl('不是链接')).toBeUndefined()
  })
})

describe('embed and page urls', () => {
  it('parses stored paths', () => {
    expect(parseOnlineVideo('bilibili:BV1sFUtzoErg?p=2')).toEqual({ platform: 'bilibili', id: 'BV1sFUtzoErg', part: 2 })
    expect(parseOnlineVideo('youtube:dQw4w9WgXcQ')).toEqual({ platform: 'youtube', id: 'dQw4w9WgXcQ', part: 1 })
    expect(parseOnlineVideo('assets/abc.mp4')).toBeUndefined()
  })

  it('builds bilibili embeds that seek by reloading with t', () => {
    const url = new URL(onlineVideoEmbed({ platform: 'bilibili', id: 'BV1sFUtzoErg', part: 2 }, {
      origin: 'http://tauri.localhost', start: 60.7, autoplay: true,
    }))
    expect(url.origin).toBe('https://player.bilibili.com')
    expect(Object.fromEntries(url.searchParams)).toMatchObject({ bvid: 'BV1sFUtzoErg', p: '2', t: '60', autoplay: '1', high_quality: '1' })
  })

  it('builds youtube embeds with the js api and origin', () => {
    const url = new URL(onlineVideoEmbed({ platform: 'youtube', id: 'dQw4w9WgXcQ', part: 1 }, { origin: 'http://tauri.localhost' }))
    expect(url.pathname).toBe('/embed/dQw4w9WgXcQ')
    expect(url.searchParams.get('enablejsapi')).toBe('1')
    expect(url.searchParams.get('origin')).toBe('http://tauri.localhost')
  })

  it('builds page urls with time', () => {
    expect(onlineVideoPage({ platform: 'bilibili', id: 'BV1sFUtzoErg', part: 2 }, 90)).toBe('https://www.bilibili.com/video/BV1sFUtzoErg/?p=2&t=90')
    expect(onlineVideoPage({ platform: 'youtube', id: 'dQw4w9WgXcQ', part: 1 }, 65)).toBe('https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=65s')
  })
})
