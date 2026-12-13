// 日志周/月视图的纯展示规则:周起始、月历网格、月份翻页与按天分组。
// 全部使用本地自然日 `YYYY-MM-DD`(与 ADR 0003 的归属日语义一致),不经过 UTC 瞬时换算。

import { addLocalDays, startOfWeek } from './schedule'
import { localDateString } from './time'

/** 月历固定 6 行 × 7 列,避免不同月份行数变化导致页面跳动。 */
export const MONTH_GRID_DAYS = 42

export interface MonthCell {
  /** 本地自然日 `YYYY-MM-DD`。 */
  date: string
  /** 是否属于当前查看月份(前后月的补位格为 false)。 */
  inMonth: boolean
}

function dateParts(day: string): [number, number, number] | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(day)
  if (!m) return null
  const y = Number(m[1])
  const mo = Number(m[2])
  const da = Number(m[3])
  const d = new Date(y, mo - 1, da, 12, 0, 0, 0)
  if (d.getFullYear() !== y || d.getMonth() !== mo - 1 || d.getDate() !== da) return null
  return [y, mo, da]
}

function pad2(n: number): string {
  return n < 10 ? '0' + n : String(n)
}

/** 所在月第一天;非法输入原样返回。 */
export function startOfMonth(day: string): string {
  const parts = dateParts(day)
  if (!parts) return day
  return `${parts[0]}-${pad2(parts[1])}-01`
}

/** 月份标题,如 `2026年12月`;非法输入原样返回。 */
export function monthLabel(day: string): string {
  const parts = dateParts(day)
  if (!parts) return day
  return `${parts[0]}年${parts[1]}月`
}

/**
 * 月历网格:从当月 1 日所在周的周一(中文习惯)起,连续 42 天。
 * 前后月补位格保留真实日期,便于点选/显示周几。
 */
export function monthGrid(day: string): MonthCell[] {
  if (dateParts(day) === null) return []
  const first = startOfMonth(day)
  const start = startOfWeek(first)
  const month = first.slice(0, 7)
  return Array.from({ length: MONTH_GRID_DAYS }, (_, i) => {
    const date = addLocalDays(start, i)
    return { date, inMonth: date.startsWith(month) }
  })
}

/**
 * 按自然月翻页:尽量保留日号,目标月没有该日时收敛到月末
 * (如 1-31 → 2-28/29)。非法输入原样返回。
 */
export function shiftMonth(day: string, delta: number): string {
  const parts = dateParts(day)
  if (!parts || !Number.isFinite(delta)) return day
  const [y, mo, da] = parts
  const target = new Date(y, mo - 1 + Math.trunc(delta), 1, 12, 0, 0, 0)
  const lastDay = new Date(target.getFullYear(), target.getMonth() + 1, 0, 12, 0, 0, 0).getDate()
  const safe = new Date(target.getFullYear(), target.getMonth(), Math.min(da, lastDay), 12, 0, 0, 0)
  return localDateString(safe.toISOString())
}

/** 按 `date` 字段分组;组内保持输入顺序(后端已按时刻排序)。 */
export function groupByDate<T extends { date: string }>(items: T[]): Record<string, T[]> {
  const out: Record<string, T[]> = {}
  for (const item of items) {
    ;(out[item.date] ??= []).push(item)
  }
  return out
}

/** 截取最多 `max` 条用于展示,返回被隐藏的条数(供红点/`+N` 使用)。 */
export function visibleSlice<T>(items: T[], max: number): { visible: T[]; hidden: number } {
  const limit = Math.max(0, Math.trunc(Number.isFinite(max) ? max : 0))
  const visible = items.slice(0, limit)
  return { visible, hidden: items.length - visible.length }
}
