import type { Element, ElementContent, Root, RootContent, Text } from 'hast'
import type { Image, ImageReference } from 'mdast'
import { fromMarkdown } from 'mdast-util-from-markdown'
import { gfmFromMarkdown } from 'mdast-util-gfm'
import { defaultHandlers, toHast } from 'mdast-util-to-hast'
import { gfm } from 'micromark-extension-gfm'
import { h, type FunctionalComponent, type VNodeChild } from 'vue'
import { formatRange, leadingTimestamp } from './video/timestamp'
import { onlineVideoPattern, parseOnlineVideo, videoPlatformLabel, type OnlineVideo } from './video/video-source'

export type ImageAlignment = 'left' | 'center' | 'right'
export type ImageLayout = { width?: number; align: ImageAlignment }
type Caption = { addedAt?: string; caption?: string }
export type ImagePart = ImageLayout & Caption & {
  path: string
  alt: string
  start: number
  markup: string
  baseMarkup: string
}
/** 视频块里的一个视频。online 为空表示本地视频，path 是 assets 路径；否则 path 是 bilibili:… / youtube:… */
export type VideoPart = Caption & {
  path: string; start: number; markup: string; width: number; align: ImageAlignment; online?: OnlineVideo
}
export type BlockMarkdown = { tree: Root; images: ImagePart[]; videos: VideoPart[]; hasTimestamp: boolean }

const extensions = [gfm()]
const mdastExtensions = [gfmFromMarkdown()]
const localImage = /^assets\/[0-9a-f]{12}(?:[0-9a-f]{52})?\.(?:png|jpg|gif|webp|bmp)$/
const localVideo = new RegExp(String.raw`\{\{video (assets\/[0-9a-f]{12}(?:[0-9a-f]{52})?\.(?:mp4|webm)|${onlineVideoPattern})\}\}`
  + String.raw`(?:\{width=([1-9][0-9]{0,4}) align=(left|center|right)\})?`, 'g')
const videoCaption = /^ <!-- video(?: added=(\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}Z))?(?: caption=([^\s]*))? -->/
const imageLayout = /^ <!-- image width=(auto|[1-9][0-9]{0,4}) align=(left|center|right)(?: added=(\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}Z))?(?: caption=([^\s]*))? -->/
const allowedTags = new Set([
  'a', 'blockquote', 'br', 'code', 'del', 'em', 'h1', 'h2', 'h3', 'h4', 'h5', 'h6', 'hr',
  'input', 'li', 'ol', 'p', 'pre', 'section', 'strong', 'sup', 'table', 'tbody', 'td', 'th', 'thead', 'tr', 'ul',
])

export function isLocalImage(path: string) {
  return localImage.test(path)
}

function captionAttributes({ addedAt, caption }: Caption) {
  const added = addedAt ? ` added=${addedAt}` : ''
  const text = caption === undefined ? '' : ` caption=${encodeURIComponent(caption)}`
  return added + text
}

export function videoMarkup(path: string, width = 560, align: ImageAlignment = 'center', caption: Caption = {}) {
  const markup = `{{video ${path}}}{width=${width} align=${align}}`
  const attributes = captionAttributes(caption)
  return attributes ? `${markup} <!-- video${attributes} -->` : markup
}

export function imageMarkup(base: string, { width, align }: ImageLayout, { addedAt, caption }: Caption = {}) {
  if (!width && align === 'left' && !addedAt && caption === undefined) return base
  return `${base} <!-- image width=${width ?? 'auto'} align=${align}${captionAttributes({ addedAt, caption })} -->`
}

function readCaption(encoded?: string) {
  if (encoded === undefined) return undefined
  try {
    return decodeURIComponent(encoded)
  } catch {
    return encoded
  }
}

function webUrl(url: string, allowMail = false) {
  try {
    const parsed = new URL(url)
    if (parsed.protocol === 'https:' || parsed.protocol === 'http:' || (allowMail && parsed.protocol === 'mailto:')) {
      return parsed.href
    }
  } catch {
    return undefined
  }
}

export function parseBlockMarkdown(source: string, blockId: number, sourceOffset = 0): BlockMarkdown {
  const parsed = fromMarkdown(source, { extensions, mdastExtensions })
  const images: ImagePart[] = []
  const videos: VideoPart[] = []
  const timestamp = leadingTimestamp(source)
  let hasTimestamp = false
  function renderImage(node: Image | ImageReference, url: string): ElementContent {
    const path = isLocalImage(url) ? url : webUrl(url)
    const start = node.position?.start.offset
    const end = node.position?.end.offset
    if (!path || start === undefined || end === undefined) {
      return { type: 'text', value: node.alt ?? '' }
    }
    const baseMarkup = source.slice(start, end)
    const layout = source.slice(end).match(imageLayout)
    const index = images.push({
      path, alt: node.alt ?? '', start: start + sourceOffset, baseMarkup,
      markup: baseMarkup + (layout?.[0] ?? ''),
      width: layout?.[1] && layout[1] !== 'auto' ? Number(layout[1]) : undefined,
      align: (layout?.[2] as ImageAlignment | undefined) ?? 'left',
      addedAt: layout?.[3],
      caption: readCaption(layout?.[4]),
    }) - 1
    return { type: 'element', tagName: 'note-image', properties: { index }, children: [] }
  }
  const tree = toHast(parsed, {
    clobberPrefix: `block-${blockId}-`,
    handlers: {
      text: (state, node) => {
        const text = defaultHandlers.text(state, node) as Text
        const sourceStart = node.position?.start.offset
        const sourceEnd = node.position?.end.offset
        if (sourceStart === undefined || sourceEnd === undefined) return text
        const children: ElementContent[] = []
        let start = 0
        let offset = sourceStart
        if (sourceStart === 0 && timestamp && text.value.startsWith(timestamp.markup)) {
          children.push({ type: 'element', tagName: 'note-timestamp', children: [], properties: {
            markup: timestamp.markup, seconds: timestamp.start, ...(timestamp.end === undefined ? {} : { until: timestamp.end }),
          } })
          hasTimestamp = true
          start = offset = timestamp.markup.length
        }
        for (const match of text.value.matchAll(localVideo)) {
          const markup = match[0]
          const position = source.indexOf(markup, offset)
          if (position < 0 || position + markup.length > sourceEnd) continue
          const caption = source.slice(position + markup.length).match(videoCaption)
          if (match.index > start) children.push({ type: 'text', value: text.value.slice(start, match.index) })
          const index = videos.push({
            path: match[1], online: parseOnlineVideo(match[1]),
            start: position + sourceOffset, markup: markup + (caption?.[0] ?? ''),
            width: match[2] ? Number(match[2]) : 560,
            align: (match[3] as ImageAlignment | undefined) ?? 'center',
            addedAt: caption?.[1], caption: readCaption(caption?.[2]),
          }) - 1
          children.push({ type: 'element', tagName: 'note-video', properties: { index }, children: [] })
          start = match.index + markup.length
          offset = position + markup.length
        }
        if (!children.length) return text
        if (start < text.value.length) children.push({ type: 'text', value: text.value.slice(start) })
        return children
      },
      image: (_state, node) => renderImage(node, node.url),
      imageReference: (state, node) => {
        const definition = state.definitionById.get(node.identifier.toUpperCase())
        return renderImage(node, definition?.url ?? '')
      },
    },
  }) as Root
  return { tree, images, videos, hasTimestamp }
}

export function markdownText(markdown: BlockMarkdown) {
  function text(node: RootContent): string {
    if (node.type === 'text') return node.value
    if (node.type !== 'element') return ''
    if (node.tagName === 'note-image') return markdown.images[Number(node.properties.index)]?.alt || '图片'
    if (node.tagName === 'note-video') {
      return videoPlatformLabel(markdown.videos[Number(node.properties.index)]?.online?.platform ?? 'local')
    }
    if (node.tagName === 'note-timestamp') return String(node.properties.markup)
    return node.children.map(text).join('')
  }
  return markdown.tree.children.map(text).join(' ').trim()
}

type MarkdownProps = {
  markdown: BlockMarkdown
  openPage: (title: string) => void
  openLink: (url: string) => void
  openBlock?: (id: number) => void
  seekVideo?: (seconds: number, end?: number) => void
}

function wikiText(text: string, openPage: MarkdownProps['openPage'], openBlock?: MarkdownProps['openBlock']): VNodeChild[] {
  const parts: VNodeChild[] = []
  const pattern = /#?\[\[([^\[\]\r\n]+)\]\]|(?<![\p{L}\p{M}\p{N}_/#])#([\p{L}\p{M}\p{N}_-]+)|\(\((\d+)\)\)/gu
  let start = 0
  for (const match of text.matchAll(pattern)) {
    if (match.index > start) parts.push(text.slice(start, match.index))
    if (match[3]) {
      const id = Number(match[3])
      parts.push(openBlock && Number.isSafeInteger(id) ? h('button', {
        class: 'inline-link', type: 'button', onClick: (event: MouseEvent) => { event.stopPropagation(); openBlock(id) },
      }, '块引用 ' + id) : match[0])
      start = match.index + match[0].length
      continue
    }
    const title = (match[1] ?? match[2]).trim()
    const tag = match[0].startsWith('#')
    parts.push(title ? h('button', {
      class: tag ? 'inline-link' : 'inline-link page-reference',
      type: 'button',
      'aria-label': tag ? undefined : title,
      onClick: (event: MouseEvent) => { event.stopPropagation(); openPage(title) },
    }, tag ? `#${title}` : `{${title}}`) : match[0])
    start = match.index + match[0].length
  }
  if (start < text.length) parts.push(text.slice(start))
  return parts
}

function linkProps(node: Element, openLink: MarkdownProps['openLink']) {
  const raw = String(node.properties.href ?? '')
  const href = raw.startsWith('#') ? raw : webUrl(raw, true)
  if (!href) return undefined
  return {
    href,
    title: node.properties.title,
    id: node.properties.id,
    onClick(event: MouseEvent) {
      event.stopPropagation()
      event.preventDefault()
      if (href.startsWith('#')) {
        const hash = href.slice(1)
        document.getElementById(hash)?.scrollIntoView({ block: 'nearest' })
      } else openLink(href)
    },
  }
}

export const MarkdownContent: FunctionalComponent<MarkdownProps, Record<string, never>, {
  image: (props: { image: ImagePart }) => VNodeChild
  video: (props: { video: VideoPart }) => VNodeChild
}> = (props, { slots }) => {
  function render(node: RootContent, literal = false): VNodeChild {
    if (node.type === 'text') return literal ? node.value : wikiText(node.value, props.openPage, props.openBlock)
    if (node.type !== 'element') return null

    const tag = node.tagName
    if (tag === 'note-timestamp') {
      const markup = String(node.properties.markup)
      const seek = props.seekVideo
      const start = Number(node.properties.seconds)
      const end = node.properties.until === undefined ? undefined : Number(node.properties.until)
      const label = formatRange({ start, end })
      return seek ? h('button', {
        class: end === undefined ? 'video-timestamp' : 'video-timestamp video-range',
        type: 'button',
        'aria-label': end === undefined ? `跳转到 ${label}` : `播放片段 ${label}`,
        onClick: (event: MouseEvent) => { event.stopPropagation(); seek(start, end) },
      }, label) : markup
    }
    if (tag === 'note-image') {
      const image = props.markdown.images[Number(node.properties.index)]
      return image ? slots.image?.({ image }) ?? image.alt : null
    }
    if (tag === 'note-video') {
      const video = props.markdown.videos[Number(node.properties.index)]
      return video ? slots.video?.({ video }) ?? video.path : null
    }
    const children = node.children.map((child) => render(child, literal || tag === 'code' || tag === 'a'))
    if (!allowedTags.has(tag)) return children
    if (tag === 'a') {
      const link = linkProps(node, props.openLink)
      return link ? h('a', link, children) : h('span', children)
    }
    if (tag === 'input') {
      return h('input', { type: 'checkbox', checked: node.properties.checked, disabled: true })
    }
    if (tag === 'br' || tag === 'hr') return h(tag)
    const element = h(tag, {
      id: node.properties.id,
      start: tag === 'ol' ? node.properties.start : undefined,
      align: tag === 'td' || tag === 'th' ? node.properties.align : undefined,
    }, children)
    return tag === 'table' ? h('div', { class: 'markdown-table' }, element) : element
  }
  return h('div', { class: 'block-markdown' }, props.markdown.tree.children.map((node) => render(node)))
}
MarkdownContent.props = ['markdown', 'openPage', 'openLink', 'openBlock', 'seekVideo']
