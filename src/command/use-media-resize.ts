import { computed, ref, type Ref } from 'vue'

export function useMediaResize(
  row: Ref<HTMLElement | undefined>,
  frame: Ref<HTMLElement | undefined>,
  width: () => number | undefined,
  disabled: () => boolean,
  saveWidth: (width: number) => void,
) {
  const resize = ref<{ pointerId: number; x: number; y: number; width: number; ratio: number; limit: number }>()
  const previewWidth = ref<number>()
  const displayWidth = computed(() => previewWidth.value ?? width())

  function fitWidth(value: number, limit: number) {
    return Math.round(Math.max(Math.min(40, limit), Math.min(value, limit)))
  }

  function startResize(event: PointerEvent) {
    if (disabled() || event.button !== 0 || !frame.value || !row.value) return
    event.preventDefault()
    const rect = frame.value.getBoundingClientRect()
    resize.value = {
      pointerId: event.pointerId,
      x: event.clientX, y: event.clientY, width: rect.width,
      ratio: rect.height / Math.max(rect.width, 1),
      limit: Math.floor(row.value.clientWidth),
    }
    const handle = event.currentTarget as HTMLElement
    handle.setPointerCapture(event.pointerId)
  }

  function moveResize(event: PointerEvent) {
    const drag = resize.value
    if (!drag || drag.pointerId !== event.pointerId) return
    const dx = event.clientX - drag.x
    const dy = event.clientY - drag.y
    const delta = (dx + dy * drag.ratio) / (1 + drag.ratio ** 2)
    previewWidth.value = fitWidth(drag.width + delta, drag.limit)
  }

  function stopResize(event: PointerEvent, save: boolean) {
    const drag = resize.value
    if (!drag || drag.pointerId !== event.pointerId) return
    const value = previewWidth.value
    resize.value = undefined
    previewWidth.value = undefined
    if (save && value && value !== Math.round(drag.width)) saveWidth(value)
  }

  function nudgeResize(delta: number) {
    if (disabled() || !frame.value || !row.value) return
    const current = frame.value.getBoundingClientRect().width
    const next = fitWidth(current + delta, row.value.clientWidth)
    if (next && next !== Math.round(current)) saveWidth(next)
  }

  return { resize, displayWidth, startResize, moveResize, stopResize, nudgeResize }
}
