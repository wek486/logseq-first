export type Cue = { start:number; end:number; text:string }
export type Track = { file:string; cues:Cue[] }
export type Mode = 'points' | 'cards' | 'both'
export type Suggestion = { selected:boolean; cue:Cue; text:string; answer?:string }

function milliseconds(value:string) {
  const m = value.match(/^(?:(\d{1,3}):)?(\d{1,2}):([0-5]\d)[.,](\d{1,3})$/)
  if (!m || (m[1] && Number(m[2]) >= 60)) throw new Error('时间格式无效，' + value)
  return (Number(m[1] || 0)*3600 + Number(m[2])*60 + Number(m[3]))*1000 + Number(m[4]!.padEnd(3,'0'))
}

export function decodeTrack(bytes:ArrayBuffer) {
  const a = new Uint8Array(bytes)
  const encoding = a[0] === 255 && a[1] === 254 ? 'utf-16le' : a[0] === 254 && a[1] === 255 ? 'utf-16be' : 'utf-8'
  try { return new TextDecoder(encoding, { fatal:true }).decode(a) }
  catch { return new TextDecoder('gb18030', { fatal:true }).decode(a) }
}

export function parseSubtitles(raw:string):Cue[] {
  const cues:Cue[] = []
  for (const block of raw.replace(/^\uFEFF/,'').replace(/\r\n?/g,'\n').trim().split(/\n[ \t]*\n+/)) {
    const rows = block.trim().split('\n')
    if (/^(NOTE|STYLE|REGION)(\s|$)/.test(rows[0] ?? '')) continue
    const at = rows.findIndex(s => s.includes('-->'))
    if (at === -1 && /^WEBVTT(?:\s|$)/.test(block)) continue
    const timing = rows[at]?.trim().match(/^(\S+)\s*-->\s*(\S+)/)
    if (!timing || at > 1) throw new Error('无法识别第 ' + (cues.length+1) + ' 段字幕，请检查 SRT / WebVTT 格式')
    const start = milliseconds(timing[1]!), end = milliseconds(timing[2]!)
    if (end <= start) throw new Error('结束时间必须晚于开始时间，' + timing[1])
    const text = rows.slice(at+1).join(' ').replace(/<\/?(?:b|i|u|c|v|lang|ruby|rt)(?:[.\s][^>]*)?>|<[\d:.]+>/gi,'')
      .replace(/\{\\[^}]*\}/g,'').replace(/&lt;/g,'<').replace(/&gt;/g,'>').replace(/&nbsp;/g,' ').replace(/&amp;/g,'&').trim()
    if (text) cues.push({start,end,text})
  }
  if (!cues.length || cues.length > 50000) throw new Error('请选择包含 1–50000 条有效字幕的文件')
  return cues.sort((a,b)=>a.start-b.start)
}

export function currentCue(cues:Cue[],ms:number) {
  let lo = 0, hi = cues.length
  while (lo < hi) {
    const mid = (lo+hi) >>> 1
    if (cues[mid]!.start <= ms) lo = mid + 1
    else hi = mid
  }
  const cue = cues[lo-1]
  return cue && ms < cue.end ? cue : undefined
}

// Account for the exact JSON rows sent to the provider, including cue numbers.
export function batches(cues:Cue[],max:number) {
  const limit = Math.min(12000,max)
  const groups:Cue[][] = []
  let group:Cue[] = [], size = 2
  for (const cue of cues) {
    const amount = JSON.stringify([group.length+1,cue.text]).length + 1
    if (amount+2 > limit) throw new Error('单条字幕过长，请先拆分')
    if (size+amount > limit) { groups.push(group); group = []; size = 2 }
    group.push(cue)
    size += amount
  }
  if (group.length) groups.push(group)
  return groups
}

export function suggestions(raw:string, cues:Cue[], mode:Mode):Suggestion[] {
  let rows:unknown
  try { rows = JSON.parse(raw.trim().replace(/^```(?:json)?\s*/i,'').replace(/\s*```$/,'')) }
  catch { throw new Error('模型没有返回有效 JSON，请重试或更换模型') }
  if (!Array.isArray(rows) || rows.length>20) throw new Error('模型返回的条目格式或数量异常')
  const result:Suggestion[] = []
  for (const row of rows) {
    if (!Number.isInteger(row?.cue) || !cues[row.cue-1]) throw new Error('模型返回了无效字幕编号')
    const cue = cues[row.cue-1]!
    function field(value:unknown) {
      if (typeof value !== 'string' || !value.trim() || value.length>3000 || /!\[|\{\{video |#card\b/i.test(value))
        throw new Error('模型返回的内容不完整或带有不支持的标记，请重试')
      return value.trim()
    }
    if (mode !== 'cards') result.push({cue,selected:true,text:field(row.point)})
    if (mode !== 'points') result.push({cue,selected:true,text:field(row.question),answer:field(row.answer)})
  }
  return result
}
