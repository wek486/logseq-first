import { invoke } from '@tauri-apps/api/core'

/** 只识别本应用按内容摘要命名的图片附件。 */
export const IMAGE = /!\[([^\]\n]*)\]\((assets\/[0-9a-f]{12}(?:[0-9a-f]{52})?\.(?:png|jpg|gif|webp|bmp))\)/g

export function imagePaths(content: string) {
  return [...content.matchAll(IMAGE)].map(m => m[2])
}

export function withoutImages(content: string) {
  return content.replace(IMAGE, '').replace(/[ \t]+\n/g, '\n').trim()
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
