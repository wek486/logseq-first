import { describe, expect, it, vi } from 'vitest'
import { invoke } from '@tauri-apps/api/core'
import { parseLessons, progressWriter } from './study'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn().mockResolvedValue(undefined) }))
describe('course lessons', () => {
  const url = 'https://www.bilibili.com/video/BV1234567890/?p=3'
  it('keeps the starting part and includes the last part', () => {
    expect(parseLessons(url, 5).map(l => l.path)).toEqual([3,4,5].map(i => 'bilibili:BV1234567890?p=' + i))
    expect(parseLessons(url + '\nhttps://youtu.be/abcdefghijk')[1]?.path).toBe('youtube:abcdefghijk')
  })
  it('rejects invalid ranges and non-video URLs', () => {
    for (const n of [1, 3.5, 1003, 10000]) expect(() => parseLessons(url,n)).toThrow()
    expect(() => parseLessons('https://example.org')).toThrow()
    expect(() => parseLessons('https://youtu.be/abcdefghijk',5)).toThrow()
  })
  it('throttles writes, flushes the latest position and keeps player identities separate', () => {
    const a = progressWriter(2,7,vi.fn())
    const b = progressWriter(2,8,vi.fn())
    a(0); a(12.5,120); a(13,120); b(2); a(14,120,true); a(14,120,true)
    expect(invoke).toHaveBeenCalledTimes(3)
    expect(invoke).toHaveBeenNthCalledWith(1,'save_video_progress',{graphId:2,videoId:7,positionMs:12500,durationMs:120000,watchedMs:0})
    expect(invoke).toHaveBeenLastCalledWith('save_video_progress',{graphId:2,videoId:7,positionMs:14000,durationMs:null,watchedMs:0})
  })
  it('counts elapsed playback but skips pauses and jumps', () => {
    vi.useFakeTimers()
    try {
      const write = progressWriter(3,2,vi.fn())
      write(1)
      for (const pos of [2,2,100,102]) { vi.advanceTimersByTime(1000); write(pos, undefined, pos === 102) }
      expect(invoke).toHaveBeenLastCalledWith('save_video_progress',expect.objectContaining({ watchedMs: 2000 }))
    } finally { vi.useRealTimers() }
  })
})
