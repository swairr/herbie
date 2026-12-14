import type { JournalEntry, Todo } from '@shared/types'

/** Enter / Space 激活自定义 role=button 元素;输入法组合态下不触发。 */
export function isActivationKey(e: {
  key: string
  isComposing?: boolean
  keyCode?: number
}): boolean {
  return !isComposingKeyboardEvent(e) && (e.key === 'Enter' || e.key === ' ')
}

/** 输入法正在组合候选词。此时 Enter/Esc 属于 IME,不能当作提交/取消处理。 */
export function isComposingKeyboardEvent(e: { isComposing?: boolean; keyCode?: number }): boolean {
  return e.isComposing === true || e.keyCode === 229
}

/**
 * Esc 是否应隐藏主窗口:输入法组合态不触发;已被弹层 / 行内编辑等更内层控件
 * preventDefault 的事件也不触发(先让内层处理 Esc)。
 */
export function shouldHideOnEscape(e: {
  key: string
  isComposing?: boolean
  keyCode?: number
  defaultPrevented?: boolean
}): boolean {
  return e.key === 'Escape' && !isComposingKeyboardEvent(e) && !e.defaultPrevented
}

/**
 * Ctrl+N 快速创建:只认纯 Ctrl+N(不叠加 Shift/Alt/Meta),输入法组合态与
 * 已被内层消费的事件不触发,避免和浏览器/弹层快捷键互相抢。
 */
export function isQuickCreateShortcut(e: {
  key: string
  ctrlKey: boolean
  altKey?: boolean
  shiftKey?: boolean
  metaKey?: boolean
  isComposing?: boolean
  keyCode?: number
  defaultPrevented?: boolean
}): boolean {
  if (isComposingKeyboardEvent(e) || e.defaultPrevented) return false
  if (!e.ctrlKey || e.altKey || e.shiftKey || e.metaKey) return false
  return e.key.toLowerCase() === 'n'
}

export type KeyboardCapture = {
  key: string
  ctrlKey: boolean
  altKey: boolean
  shiftKey: boolean
  metaKey: boolean
}

export type CaptureResult =
  | { status: 'captured'; accelerator: string }
  | { status: 'cancel' }
  | { status: 'waiting' }
  | { status: 'invalid' }

function mapKey(key: string): string | null {
  switch (key) {
    case ' ':
    case 'Spacebar':
      return 'Space'
    case 'ArrowUp':
      return 'Up'
    case 'ArrowDown':
      return 'Down'
    case 'ArrowLeft':
      return 'Left'
    case 'ArrowRight':
      return 'Right'
    case 'Enter':
    case 'Return':
      return 'Enter'
    case 'Tab':
      return 'Tab'
    case 'Backspace':
      return 'Backspace'
    case 'Delete':
    case 'Del':
      return 'Delete'
    case 'Insert':
      return 'Insert'
    case 'Home':
      return 'Home'
    case 'End':
      return 'End'
    case 'PageUp':
      return 'PageUp'
    case 'PageDown':
      return 'PageDown'
    case 'PrintScreen':
      return 'PrintScreen'
    case 'CapsLock':
      return 'CapsLock'
    case 'Meta':
    case 'Control':
    case 'Shift':
    case 'Alt':
      return null
    case '+':
      return 'Plus'
    case '-':
      return 'Minus'
    case ',':
      return 'Comma'
    case '.':
      return 'Period'
    case '/':
      return 'Slash'
    case ';':
      return 'Semicolon'
    case "'":
      return 'Quote'
    case '[':
      return 'BracketLeft'
    case ']':
      return 'BracketRight'
    case '\\':
      return 'Backslash'
    case '`':
      return 'Backquote'
    default:
      if (/^F([1-9]|1[0-9]|2[0-4])$/.test(key)) return key
      if (/^[a-zA-Z0-9]$/.test(key)) return key.toUpperCase()
      return null
  }
}

export function captureAccelerator(e: KeyboardCapture): CaptureResult {
  if (e.key === 'Escape') return { status: 'cancel' }
  const mods: string[] = []
  if (e.ctrlKey) mods.push('Ctrl')
  if (e.altKey) mods.push('Alt')
  if (e.shiftKey) mods.push('Shift')
  if (e.metaKey) mods.push('Super')
  const key = mapKey(e.key)
  if (!key) return { status: 'waiting' }
  // 全局快捷键必须有 Ctrl/Alt/Super,或单按 F1–F24;裸字母/Shift+字母会劫持正常输入。
  const hasStrongModifier = e.ctrlKey || e.altKey || e.metaKey
  if (!hasStrongModifier && !/^F([1-9]|1[0-9]|2[0-4])$/.test(key)) {
    return { status: 'invalid' }
  }
  return { status: 'captured', accelerator: [...mods, key].join('+') }
}

export interface JournalDraft {
  title: string
  body: string
  date: string
  useTime: boolean
  time: string
}

/**
 * 日志编辑器是否存在未保存修改。新建条目以空标题/空正文 + `defaultDate` 为基线,
 * 编辑条目以原字段为基线;`time` 只在勾选「记录具体时刻」时参与比较(隐藏时刻不算脏)。
 */
export function isJournalDraftDirty(
  draft: JournalDraft,
  original: Pick<JournalEntry, 'title' | 'body' | 'date' | 'time'> | null,
  defaultDate: string
): boolean {
  const baseTitle = original?.title ?? ''
  const baseBody = original?.body ?? ''
  const baseDate = original?.date ?? defaultDate
  const baseTime = original?.time ?? ''
  const baseUseTime = Boolean(original?.time)
  return (
    draft.title !== baseTitle ||
    draft.body !== baseBody ||
    draft.date !== baseDate ||
    draft.useTime !== baseUseTime ||
    (draft.useTime && draft.time !== baseTime)
  )
}

/** 日志标题:优先 title,否则取正文首行;空内容回退占位。 */
export function journalHead(entry: Pick<JournalEntry, 'title' | 'body'>): string {
  if (entry.title && entry.title.trim()) return entry.title.trim()
  const idx = entry.body.indexOf('\n')
  return (idx === -1 ? entry.body : entry.body.slice(0, idx)).trim() || '(无内容)'
}

export function groupItems(todos: Todo[]): { pending: Todo[]; done: Todo[] } {
  const pending: Todo[] = []
  const done: Todo[] = []
  for (const t of todos) {
    if (t.deletedAt) continue
    if (t.completedAt) done.push(t)
    else pending.push(t)
  }
  return { pending, done }
}

export type Segment = { type: 'text'; value: string } | { type: 'url'; value: string }

export function splitLinks(text: string): Segment[] {
  const urlRe = /\bhttps?:\/\/[^\s]+/g
  const out: Segment[] = []
  let last = 0
  let m: RegExpExecArray | null
  while ((m = urlRe.exec(text)) !== null) {
    if (m.index > last) out.push({ type: 'text', value: text.slice(last, m.index) })
    out.push({ type: 'url', value: m[0] })
    last = m.index + m[0].length
  }
  if (last < text.length) out.push({ type: 'text', value: text.slice(last) })
  return out
}
