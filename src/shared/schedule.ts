// 日程计划的纯函数:本地墙钟解析、超期判定、周范围与时间轴布局。
// 计划日期/时刻均为本地语义(ADR 0005),不经过 UTC 瞬时换算。

import type { Todo } from './types'
import { localDateString, weekdayShort } from './time'

/** 时间轴拖动吸附粒度(分钟)。 */
export const SNAP_MINUTES = 15
/** 时间轴默认展示范围:06:00 – 24:00,有更早/更晚安排时由 `gridRange` 扩展。 */
export const DEFAULT_GRID_START_MIN = 6 * 60
export const DEFAULT_GRID_END_MIN = 24 * 60

function pad2(n: number): string {
  return n < 10 ? '0' + n : String(n)
}

function dateParts(day: string): [number, number, number] | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(day)
  if (!m) return null
  const y = Number(m[1])
  const mo = Number(m[2])
  const d = Number(m[3])
  if (mo < 1 || mo > 12 || d < 1 || d > 31) return null
  const dt = new Date(y, mo - 1, d, 12, 0, 0, 0)
  if (dt.getFullYear() !== y || dt.getMonth() !== mo - 1 || dt.getDate() !== d) return null
  return [y, mo, d]
}

function localDateTime(day: string, minutes: number): Date | null {
  const parts = dateParts(day)
  if (!parts) return null
  const [y, mo, d] = parts
  return new Date(y, mo - 1, d, Math.floor(minutes / 60), minutes % 60, 0, 0)
}

/** `HH:MM` / `H:MM` → 当日分钟数;非法返回 null。 */
export function timeToMinutes(value: string | null | undefined): number | null {
  if (!value) return null
  const m = /^(\d{1,2}):(\d{2})$/.exec(value.trim())
  if (!m) return null
  const h = Number(m[1])
  const mi = Number(m[2])
  if (h > 23 || mi > 59) return null
  return h * 60 + mi
}

/** 当日分钟数 → `HH:MM`;24:00 仅用于时间轴末端展示。 */
export function minutesToTime(min: number): string {
  const clamped = Math.max(0, Math.min(24 * 60, Math.round(min)))
  if (clamped === 24 * 60) return '24:00'
  return `${pad2(Math.floor(clamped / 60))}:${pad2(clamped % 60)}`
}

/** 吸附到最近的 `step` 分钟,并限制在 [0, 24:00]。 */
export function snapMinutes(min: number, step = SNAP_MINUTES): number {
  if (!Number.isFinite(min) || step <= 0) return 0
  const snapped = Math.round(min / step) * step
  return Math.max(0, Math.min(24 * 60, snapped))
}

/**
 * 时间轴拖选:把拖动起点/终点的分钟位置吸附成有序区间;不足一个吸附步长返回 null。
 * 末端最多到 23:59(待办时刻字段不接受 24:00),起点在末端附近时向前收一档。
 */
export function dragSelection(
  anchorMinutes: number,
  pointerMinutes: number,
  step = SNAP_MINUTES
): MinuteRange | null {
  if (!Number.isFinite(anchorMinutes) || !Number.isFinite(pointerMinutes) || step <= 0) {
    return null
  }
  const lo = snapMinutes(Math.min(anchorMinutes, pointerMinutes), step)
  const hi = snapMinutes(Math.max(anchorMinutes, pointerMinutes), step)
  if (hi - lo < step) return null
  const latestEnd = 24 * 60 - 1
  const startMin = Math.min(lo, 24 * 60 - step)
  const endMin = Math.min(Math.max(hi, startMin + step), latestEnd)
  if (endMin <= startMin) return null
  return { startMin, endMin }
}

/**
 * 拖拽落点:把指针处的分钟吸附到 `step`,以 `durationMin` 为时长得到落位区间。
 * 起点最多到 23:45、终点最多 23:59(计划时段不接受 24:00)。
 * 拖拽占位与真正写入计划时段共用这一计算,保证「看到的位置」就是「落下的位置」。
 */
export function dropRangeAt(
  minutes: number,
  durationMin: number,
  step = SNAP_MINUTES
): MinuteRange {
  const startMin = Math.min(snapMinutes(minutes, step), 24 * 60 - step)
  const duration = Math.max(step, Math.round(Number.isFinite(durationMin) ? durationMin : step))
  const endMin = Math.min(startMin + duration, 24 * 60 - 1)
  return { startMin, endMin }
}

/**
 * 拖动已有时间块:按「指针位置 - 抓取偏移」换算落位区间,使指针在块内的相对位置
 * 保持不变(抓起时占位框不会跳到指针顶部,向上拖也会让开始时间变早)。
 * `grabOffsetMin` 是按下点距块顶的分钟数;负值按 0 处理,超出时长也保留,
 * 这样最小高度块(视觉高度大于时间跨度)抓起时同样不会跳。
 */
export function moveRangeTo(
  pointerMinutes: number,
  grabOffsetMin: number,
  durationMin: number,
  step = SNAP_MINUTES
): MinuteRange {
  const duration = Math.max(step, Math.round(Number.isFinite(durationMin) ? durationMin : step))
  const offset = Math.max(0, Number.isFinite(grabOffsetMin) ? grabOffsetMin : 0)
  return dropRangeAt(pointerMinutes - offset, duration, step)
}

/** 计划时段是否已超期:未完成 + 有时间段看结束时刻,仅日期看自然日是否已过。 */
export function isSlotOverdue(
  todo: Pick<Todo, 'completedAt' | 'deletedAt' | 'plannedDate' | 'plannedStart' | 'plannedEnd'>,
  now: Date = new Date()
): boolean {
  if (todo.completedAt || todo.deletedAt || !todo.plannedDate) return false
  const start = timeToMinutes(todo.plannedStart)
  const end = timeToMinutes(todo.plannedEnd)
  if (start !== null && end !== null && end > start) {
    const endAt = localDateTime(todo.plannedDate, end)
    return endAt !== null && endAt.getTime() < now.getTime()
  }
  return todo.plannedDate < localDateString(now.toISOString())
}

/** 本地自然日加减天数;非法输入原样返回。 */
export function addLocalDays(day: string, delta: number): string {
  const parts = dateParts(day)
  if (!parts) return day
  const [y, mo, d] = parts
  const dt = new Date(y, mo - 1, d + delta, 12, 0, 0, 0)
  return localDateString(dt.toISOString())
}

/** `to - from` 的自然日差;非法输入返回 null。 */
export function dayDiff(from: string, to: string): number | null {
  const a = dateParts(from)
  const b = dateParts(to)
  if (!a || !b) return null
  const am = Date.UTC(a[0], a[1] - 1, a[2])
  const bm = Date.UTC(b[0], b[1] - 1, b[2])
  return Math.round((bm - am) / 86400000)
}

/** 所在周的周一(中文习惯周一开头);非法输入原样返回。 */
export function startOfWeek(day: string): string {
  const parts = dateParts(day)
  if (!parts) return day
  const [y, mo, d] = parts
  const dow = new Date(y, mo - 1, d, 12, 0, 0, 0).getDay()
  return addLocalDays(day, -((dow + 6) % 7))
}

/** 所在周的 7 天(周一 → 周日)。 */
/**
 * 打开窗口时是否应把视图切回「今天」:只有此前停留在今天、且期间跨天,
 * 才跟随新的一天;用户正在查看其他日期时不打扰。
 */
export function shouldFollowTodayOnOpen(
  followingToday: boolean,
  viewedDay: string,
  today: string
): boolean {
  return followingToday && viewedDay !== today
}

export function weekDates(day: string): string[] {
  const start = startOfWeek(day)
  return Array.from({ length: 7 }, (_, i) => addLocalDays(start, i))
}

/** 相对今天展示日期并附周几:今天 周X / 明天 周X / 昨天 周X / MM-DD 周X。 */
export function formatPlanDate(day: string, today: string): string {
  const wd = weekdayShort(day)
  const withWeekday = (label: string): string => (wd ? `${label} ${wd}` : label)
  const diff = dayDiff(today, day)
  if (diff === 0) return withWeekday('今天')
  if (diff === 1) return withWeekday('明天')
  if (diff === -1) return withWeekday('昨天')
  const parts = dateParts(day)
  if (!parts) return day
  return withWeekday(`${pad2(parts[1])}-${pad2(parts[2])}`)
}

/** 待办列表的计划 chip 文案;未安排返回空串。 */
export function formatPlanLabel(todo: Todo, today: string): string {
  if (!todo.plannedDate) return ''
  const date = formatPlanDate(todo.plannedDate, today)
  const start = timeToMinutes(todo.plannedStart)
  const end = timeToMinutes(todo.plannedEnd)
  if (start !== null && end !== null) {
    return `${date} ${minutesToTime(start)}–${minutesToTime(end)}`
  }
  return date
}

/** 周条的星期文案(周一…周日);与全站日期展示共用 `time.weekdayShort`。 */
export function weekdayLabel(day: string): string {
  return weekdayShort(day)
}

/** 周条的日号。 */
export function dayOfMonth(day: string): number {
  return dateParts(day)?.[2] ?? 0
}

export interface PositionedBlock {
  todo: Todo
  startMin: number
  endMin: number
  /** 重叠簇内的列索引(0 起)。 */
  lane: number
  /** 重叠簇的总列数;块宽度 = 1 / lanes。 */
  lanes: number
}

/** 时间轴上的分钟区间;无时长条目(如日志)可令 `endMin === startMin`。 */
export interface MinuteRange {
  startMin: number
  endMin: number
}

/**
 * 通用重叠布局:按开始时间排序,重叠簇内贪心分配列,同一簇内所有块共享列数,
 * 保证左右分栏互不遮挡。计划块与活动聚合块共用这一规则。
 *
 * `minSpanMin` 是渲染层的最小块高折算成的分钟数:块的实际高度会被 `heightFor`
 * 抬到最小像素,若分栏只按原始分钟区间判断,相邻短块在视觉上仍会互相覆盖。
 * 传入该值后按「max(结束分钟, 开始 + minSpanMin)」参与重叠判断。
 */
export function layoutRanges<T extends MinuteRange>(
  items: T[],
  minSpanMin = 0
): (T & { lane: number; lanes: number })[] {
  const pad = Number.isFinite(minSpanMin) && minSpanMin > 0 ? minSpanMin : 0
  const spanEnd = (item: T): number => Math.max(item.endMin, item.startMin + pad)
  const sorted = [...items].sort((a, b) => a.startMin - b.startMin || a.endMin - b.endMin)
  const out: (T & { lane: number; lanes: number })[] = []
  let cluster: T[] = []
  let clusterEnd = -1

  function flush(): void {
    if (cluster.length === 0) return
    const laneEnds: number[] = []
    const assigned = cluster.map((item) => {
      let lane = laneEnds.findIndex((end) => end <= item.startMin)
      if (lane === -1) {
        lane = laneEnds.length
        laneEnds.push(spanEnd(item))
      } else {
        laneEnds[lane] = spanEnd(item)
      }
      return { item, lane }
    })
    const lanes = laneEnds.length
    for (const { item, lane } of assigned) {
      out.push({ ...item, lane, lanes })
    }
    cluster = []
    clusterEnd = -1
  }

  for (const item of sorted) {
    if (cluster.length > 0 && item.startMin >= clusterEnd) flush()
    cluster.push(item)
    clusterEnd = Math.max(clusterEnd, spanEnd(item))
  }
  flush()
  return out
}

/**
 * 计算当天有时间段待办的时间轴布局。`minSpanMin` 见 `layoutRanges`。
 */
export function layoutDay(todos: Todo[], minSpanMin = 0): PositionedBlock[] {
  const items: { todo: Todo; startMin: number; endMin: number }[] = []
  for (const todo of todos) {
    const startMin = timeToMinutes(todo.plannedStart)
    const endMin = timeToMinutes(todo.plannedEnd)
    if (startMin === null || endMin === null || endMin <= startMin) continue
    items.push({ todo, startMin, endMin })
  }
  return layoutRanges(items, minSpanMin)
}

/**
 * 时间轴展示范围:默认 06:00–24:00,按传入区间的最早开始/最晚结束向外扩展,
 * 并取整到小时。日志等无时长条目可传 `endMin = startMin`。
 */
export function expandGridRange(intervals: MinuteRange[]): { startMin: number; endMin: number } {
  let start = DEFAULT_GRID_START_MIN
  let end = DEFAULT_GRID_END_MIN
  for (const item of intervals) {
    if (!Number.isFinite(item.startMin)) continue
    start = Math.min(start, Math.floor(item.startMin / 60) * 60)
    const itemEnd = Number.isFinite(item.endMin) ? item.endMin : item.startMin
    end = Math.max(end, Math.ceil(itemEnd / 60) * 60)
  }
  start = Math.max(0, start)
  end = Math.min(24 * 60, Math.max(end, start + 60))
  return { startMin: start, endMin: end }
}

/**
 * 在时间轴范围里额外纳入一个时刻(通常传当前时刻的分钟数)。
 * 用于「今天」始终能画出当前时间线:凌晨等默认范围 06:00–24:00 之外也不落空。
 * `minute` 为 `null` 或不合法时等价于 `expandGridRange`。
 */
export function gridRangeIncluding(
  intervals: MinuteRange[],
  minute: number | null
): { startMin: number; endMin: number } {
  if (minute === null || !Number.isFinite(minute)) return expandGridRange(intervals)
  return expandGridRange([...intervals, { startMin: minute, endMin: minute }])
}

/** 当天有时间段待办的展示范围(保留旧签名,内部走 `expandGridRange`)。 */
export function gridRange(todos: Todo[]): { startMin: number; endMin: number } {
  const intervals: MinuteRange[] = []
  for (const todo of todos) {
    const s = timeToMinutes(todo.plannedStart)
    const e = timeToMinutes(todo.plannedEnd)
    if (s === null) continue
    intervals.push({ startMin: s, endMin: e ?? s })
  }
  return expandGridRange(intervals)
}
