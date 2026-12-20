/** Android 原生桥：系统文件选择器、相机（拍照、录像）和照片视频选择器。只传动作名和结果，不传路径或内容。 */
type Port = { onmessage: ((event: MessageEvent<string>) => void) | null; postMessage: (action: string) => void }

export type NativeAction = 'import' | 'export' | 'pick-image' | 'pick-media' | 'take-photo' | 'record-video'
/** ok：文件操作完成；image、video：已收到一张图片或一段视频。 */
export type NativeResult = 'ok' | 'cancel' | 'image' | 'video'

export function nativeAvailable() {
  return !!(window as Window & { NoteDocuments?: Port }).NoteDocuments
}

export async function native(action: NativeAction): Promise<NativeResult> {
  const port = (window as Window & { NoteDocuments?: Port }).NoteDocuments
  if (!port) throw new Error('系统选择器不可用，请更新 Android System WebView 后重启应用。')
  try {
    const result = await new Promise<string>(resolve => {
      port.onmessage = event => resolve(event.data)
      port.postMessage(action)
    })
    if (result === 'ok' || result === 'cancel' || result === 'image' || result === 'video') return result
    throw new Error(result)
  } finally { port.onmessage = null }
}
