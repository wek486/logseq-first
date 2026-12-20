/** Android 原生桥：系统文件选择器、相机（拍照、录像）、照片视频选择器、外部链接和任务提醒。不传本机路径；只有任务提醒会把任务文字交给系统通知。 */
type Port = { onmessage: ((event: MessageEvent<string>) => void) | null; postMessage: (action: string) => void }

export type NativeAction = 'import' | 'export' | 'pick-image' | 'pick-media' | 'take-photo' | 'record-video'
/** ok：文件操作完成；image、video：已收到一张图片或一段视频。 */
export type NativeResult = 'ok' | 'cancel' | 'image' | 'video'

export function nativeAvailable() {
  return !!(window as Window & { NoteDocuments?: Port }).NoteDocuments
}

/** 用系统浏览器或邮件应用打开笔记里的链接。原生端只接受 http、https 和 mailto。 */
export async function openExternal(url: string) {
  await native(`open:${url}`)
}

export async function native(action: NativeAction | `open:${string}`): Promise<NativeResult> {
  const result = await nativeText(action)
  if (result === 'ok' || result === 'cancel' || result === 'image' || result === 'video') return result
  throw new Error(result)
}

let queue: Promise<unknown> = Promise.resolve()

/** 原生端一次只处理一个请求。后台的提醒排程会排在拍照、选文件之后，不会抢占对方的回复。 */
export function nativeText(action: string): Promise<string> {
  const port = (window as Window & { NoteDocuments?: Port }).NoteDocuments
  if (!port) return Promise.reject(new Error('系统选择器不可用，请更新 Android System WebView 后重启应用。'))
  const next = queue.catch(() => undefined).then(() => new Promise<string>(resolve => {
    port.onmessage = event => { port.onmessage = null; resolve(event.data) }
    port.postMessage(action)
  }))
  queue = next
  return next
}
