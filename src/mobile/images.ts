import { invoke } from '@tauri-apps/api/core'

/** 只识别本应用按内容摘要命名的图片附件。 */
export const IMAGE = /!\[([^\]\n]*)\]\((assets\/[0-9a-f]{12}(?:[0-9a-f]{52})?\.(?:png|jpg|gif|webp|bmp))\)/g

export function imagePaths(content: string) {
  return [...content.matchAll(IMAGE)].map(m => m[2])
}

/** 与电脑端相同的本地视频块写法：{{video assets/…}}，可带尺寸和说明注释。在线视频不在此列。 */
export const VIDEO = /\{\{video (assets\/[0-9a-f]{12}(?:[0-9a-f]{52})?\.(?:mp4|webm))\}\}(?:\{width=[1-9][0-9]{0,4} align=(?:left|center|right)\})?(?: <!-- video[^\n]*?-->)?/g

export function videoPaths(content: string) {
  return [...content.matchAll(VIDEO)].map(m => m[1])
}

/** 正文去掉图片和本地视频标记后的文字。 */
export function withoutMedia(content: string) {
  return content.replace(IMAGE, '').replace(VIDEO, '').replace(/[ \t]+\n/g, '\n').trim()
}

/** 新插入的视频块，格式与电脑端插入视频一致，电脑端可直接播放和调整尺寸。 */
export function videoMarkup(path: string) {
  return `{{video ${path}}}{width=560 align=center} <!-- video added=${new Date().toISOString()} -->`
}

const MIME: Record<string, string> = { png: 'image/png', jpg: 'image/jpeg', gif: 'image/gif', webp: 'image/webp', bmp: 'image/bmp' }
const cache = new Map<string, Promise<string>>()

/** 手机端没有资源协议白名单，按需读取字节生成 blob 地址。缺失的附件不缓存，同步后可重试。 */
export function imageUrl(path: string) {
  let url = cache.get(path)
  if (!url) {
    url = invoke<ArrayBuffer>('read_asset', { path }).then(bytes =>
      URL.createObjectURL(new Blob([bytes], { type: MIME[path.split('.').pop()!] })))
    url.catch(() => cache.delete(path))
    cache.set(path, url)
  }
  return url
}

export function forgetMissingImages() {
  // 只清除失败的项，成功的 blob 内容按摘要命名，永不改变。
  for (const [path, url] of cache) url.catch(() => cache.delete(path))
}
