import { describe, expect, it } from 'vitest'
import { parseSubtitles, decodeTrack, currentCue, batches, suggestions } from './subtitles'

describe('subtitle import and study notes',()=>{
  const track = parseSubtitles('\uFEFF1\r\n00:00:01,250 --> 00:00:03,500\r\n<b>第一行</b>\r\n第二行\r\n\r\n2\r\n00:01:00,000 --> 00:01:03,123\r\n后续')
  it('keeps millisecond timing, multiline text and silent gaps',()=>{
    expect(track[0]).toEqual({start:1250,end:3500,text:'第一行 第二行'})
    expect(currentCue(track,1249)).toBeUndefined()
    expect(currentCue(track,1250)).toBe(track[0])
    expect(currentCue(track,3500)).toBeUndefined()
    expect(currentCue(track,60300)).toBe(track[1])
  })
  it('accepts WebVTT ids, positioning, captions and notes',()=>{
    const vtt='WEBVTT\n\nNOTE not a cue\n\ncue-id\n00:01.500 --> 00:03.500 align:start\n<v Speaker>Hello &amp; <c.red>world</c>'
    expect(parseSubtitles(vtt)).toEqual([{start:1500,end:3500,text:'Hello & world'}])
    expect(decodeTrack(new Uint8Array([255,254,65,0]).buffer)).toBe('A')
    expect(decodeTrack(new Uint8Array([196,227,186,195]).buffer)).toBe('你好')
    expect(()=>parseSubtitles('00:03.000 --> 00:02.000\nbad')).toThrow()
    expect(()=>parseSubtitles('WEBVTT\n')).toThrow()
  })
  it('batches within configured size without losing cues',()=>{
    const groups=batches(track,20)
    expect(groups.length).toBe(2)
    expect(groups.flat()).toEqual(track)
    expect(()=>batches(track,3)).toThrow()
  })
  it('binds both item types to a real cue and rejects invalid model output',()=>{
    const raw='[{"cue":2,"point":"知识点","question":"问题","answer":"答案"}]'
    expect(suggestions(raw,track,'both')).toEqual([
      {selected:true,cue:track[1],text:'知识点'},
      {selected:true,cue:track[1],text:'问题',answer:'答案'},
    ])
    expect(suggestions(raw,track,'points')).toHaveLength(1)
    for(const bad of ['[]x','[{"cue":3,"point":"x"}]','[{"cue":1,"question":"x"}]','[{"cue":1,"point":"![](foo)"}]'])
      expect(()=>suggestions(bad,track,'both')).toThrow()
  })
})
