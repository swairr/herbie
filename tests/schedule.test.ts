import { describe, it, expect } from 'vitest'
import {
  timeToMinutes,
  minutesToTime,
  snapMinutes,
  isSlotOverdue,
  addLocalDays,
  startOfWeek,
  weekDates,
  formatPlanDate,
  formatPlanLabel,
  weekdayLabel,
  layoutDay,
  gridRange,
  expandGridRange,
  gridRangeIncluding,
  dragSelection,
  shouldFollowTodayOnOpen,
  dropRangeAt,
  moveRangeTo,
  DEFAULT_GRID_START_MIN,
  DEFAULT_GRID_END_MIN
} from '@shared/schedule'
import { localDateString } from '@shared/time'
import type { Todo } from '@shared/types'

function todo(partial: Partial<Todo> = {}): Todo {
  return {
    id: 't',
    title: 'T',
    detail: '',
    createdAt: '2026-11-02T00:00:00.000Z',
    updatedAt: '2026-11-02T00:00:00.000Z',
    completedAt: null,
    deletedAt: null,
    sortOrder: 0,
    plannedDate: null,
    plannedStart: null,
    plannedEnd: null,
    ...partial
  }
}

const NOW = new Date(2026, 10, 2, 12, 0, 0, 0)
const TODAY = localDateString(NOW.toISOString())

describe('plan time helpers', () => {
  it('parses wall-clock HH:MM', () => {
    expect(timeToMinutes('09:30')).toBe(570)
    expect(timeToMinutes('9:05')).toBe(545)
    expect(timeToMinutes('00:00')).toBe(0)
    expect(timeToMinutes('23:59')).toBe(1439)
  })

  it('rejects malformed or out-of-range times', () => {
    expect(timeToMinutes(null)).toBeNull()
    expect(timeToMinutes('')).toBeNull()
    expect(timeToMinutes('24:00')).toBeNull()
    expect(timeToMinutes('09:60')).toBeNull()
    expect(timeToMinutes('9')).toBeNull()
  })

  it('formats minutes and keeps 24:00 for the grid end', () => {
    expect(minutesToTime(0)).toBe('00:00')
    expect(minutesToTime(570)).toBe('09:30')
    expect(minutesToTime(1440)).toBe('24:00')
  })

  it('snaps to the nearest step and clamps to a day', () => {
    expect(snapMinutes(62)).toBe(60)
    expect(snapMinutes(68)).toBe(75)
    expect(snapMinutes(-5)).toBe(0)
    expect(snapMinutes(1450)).toBe(1440)
    expect(snapMinutes(62, 30)).toBe(60)
  })
})

describe('isSlotOverdue', () => {
  it('is overdue when a timed slot ended before now', () => {
    expect(
      isSlotOverdue(todo({ plannedDate: TODAY, plannedStart: '09:00', plannedEnd: '10:00' }), NOW)
    ).toBe(true)
  })

  it('is not overdue while the slot is still running or later today', () => {
    expect(
      isSlotOverdue(todo({ plannedDate: TODAY, plannedStart: '11:00', plannedEnd: '13:00' }), NOW)
    ).toBe(false)
    expect(
      isSlotOverdue(todo({ plannedDate: TODAY, plannedStart: '13:00', plannedEnd: '14:00' }), NOW)
    ).toBe(false)
  })

  it('date-only slots are overdue only after the day ends', () => {
    const today = todo({ plannedDate: TODAY })
    expect(isSlotOverdue(today, NOW)).toBe(false)
    expect(isSlotOverdue({ ...today, plannedDate: addLocalDays(TODAY, -1) }, NOW)).toBe(true)
  })

  it('done or deleted todos are never overdue', () => {
    const late = {
      plannedDate: addLocalDays(TODAY, -2),
      plannedStart: '09:00',
      plannedEnd: '10:00'
    }
    expect(isSlotOverdue(todo({ ...late, completedAt: '2026-11-01T10:00:00.000Z' }), NOW)).toBe(
      false
    )
    expect(isSlotOverdue(todo({ ...late, deletedAt: '2026-11-01T10:00:00.000Z' }), NOW)).toBe(false)
  })

  it('is never overdue without a planned date', () => {
    expect(isSlotOverdue(todo(), NOW)).toBe(false)
  })
})

describe('local day helpers', () => {
  it('adds days across month and year boundaries', () => {
    expect(addLocalDays('2026-11-02', -1)).toBe('2026-11-01')
    expect(addLocalDays('2026-11-02', 30)).toBe('2026-12-02')
    expect(addLocalDays('2026-12-31', 1)).toBe('2027-01-01')
    expect(addLocalDays('bad', 1)).toBe('bad')
  })

  it('weeks start on Monday', () => {
    expect(startOfWeek('2026-11-02')).toBe('2026-11-02')
    expect(startOfWeek('2026-11-05')).toBe('2026-11-02')
    expect(startOfWeek('2026-11-08')).toBe('2026-11-02')
    expect(weekDates('2026-11-05')).toEqual([
      '2026-11-02',
      '2026-11-03',
      '2026-11-04',
      '2026-11-05',
      '2026-11-06',
      '2026-11-07',
      '2026-11-08'
    ])
  })

  it('labels weekdays Monday-first', () => {
    expect(weekdayLabel('2026-11-02')).toBe('周一')
    expect(weekdayLabel('2026-11-08')).toBe('周日')
  })

  it('formats dates relative to today with weekday', () => {
    expect(formatPlanDate(TODAY, TODAY)).toBe('今天 周一')
    expect(formatPlanDate(addLocalDays(TODAY, 1), TODAY)).toBe('明天 周二')
    expect(formatPlanDate(addLocalDays(TODAY, -1), TODAY)).toBe('昨天 周日')
    expect(formatPlanDate('2026-12-25', TODAY)).toBe('12-25 周五')
  })

  it('formats a todo plan chip', () => {
    expect(formatPlanLabel(todo(), TODAY)).toBe('')
    expect(formatPlanLabel(todo({ plannedDate: TODAY }), TODAY)).toBe('今天 周一')
    expect(
      formatPlanLabel(
        todo({ plannedDate: TODAY, plannedStart: '09:00', plannedEnd: '10:30' }),
        TODAY
      )
    ).toBe('今天 周一 09:00–10:30')
  })
})

describe('layoutDay', () => {
  it('orders blocks and separates overlaps into lanes', () => {
    const a = todo({ id: 'a', plannedDate: TODAY, plannedStart: '09:00', plannedEnd: '10:00' })
    const b = todo({ id: 'b', plannedDate: TODAY, plannedStart: '09:30', plannedEnd: '10:30' })
    const c = todo({ id: 'c', plannedDate: TODAY, plannedStart: '11:00', plannedEnd: '12:00' })
    const untimed = todo({ id: 'u', plannedDate: TODAY })

    const out = layoutDay([c, untimed, b, a])
    expect(out.map((x) => x.todo.id)).toEqual(['a', 'b', 'c'])
    expect(out.map((x) => x.lane)).toEqual([0, 1, 0])
    expect(out.map((x) => x.lanes)).toEqual([2, 2, 1])
    expect(out[0].startMin).toBe(540)
    expect(out[0].endMin).toBe(600)
  })

  it('accounts for the minimum rendered span when assigning lanes', () => {
    const a = todo({ id: 'a', plannedDate: TODAY, plannedStart: '09:00', plannedEnd: '09:15' })
    const b = todo({ id: 'b', plannedDate: TODAY, plannedStart: '09:15', plannedEnd: '09:30' })
    // 原始区间相邻,不分栏;渲染最小高度会互相覆盖,传 minSpanMin 后拆成两栏。
    expect(layoutDay([a, b]).map((x) => x.lanes)).toEqual([1, 1])
    const out = layoutDay([a, b], 30)
    expect(out.map((x) => x.lane)).toEqual([0, 1])
    expect(out.map((x) => x.lanes)).toEqual([2, 2])
  })

  it('keeps short blocks in one lane when the minimum span does not overlap', () => {
    const a = todo({ id: 'a', plannedDate: TODAY, plannedStart: '09:00', plannedEnd: '09:15' })
    const b = todo({ id: 'b', plannedDate: TODAY, plannedStart: '09:30', plannedEnd: '09:45' })
    const out = layoutDay([a, b], 30)
    expect(out.map((x) => x.lanes)).toEqual([1, 1])
  })

  it('skips untimed and malformed slots', () => {
    const out = layoutDay([
      todo({ id: 'u' }),
      todo({ id: 'bad', plannedStart: '10:00', plannedEnd: '09:00' })
    ])
    expect(out).toEqual([])
  })
})

describe('shouldFollowTodayOnOpen', () => {
  it('follows the new day only when the view was on today', () => {
    expect(shouldFollowTodayOnOpen(true, '2026-12-08', '2026-12-09')).toBe(true)
  })

  it('does nothing when today has not changed', () => {
    expect(shouldFollowTodayOnOpen(true, '2026-12-09', '2026-12-09')).toBe(false)
  })

  it('never hijacks a view the user moved to another day', () => {
    expect(shouldFollowTodayOnOpen(false, '2026-12-01', '2026-12-09')).toBe(false)
  })
})

describe('dragSelection', () => {
  it('snaps both ends and keeps an ordered range in either drag direction', () => {
    expect(dragSelection(542, 603)).toEqual({ startMin: 540, endMin: 600 })
    expect(dragSelection(603, 542)).toEqual({ startMin: 540, endMin: 600 })
  })

  it('ignores a drag shorter than one snap step', () => {
    expect(dragSelection(542, 545)).toBeNull()
    expect(dragSelection(542, 542)).toBeNull()
  })

  it('caps the end at 23:59 and keeps the start inside the day', () => {
    expect(dragSelection(23 * 60, 24 * 60)).toEqual({ startMin: 23 * 60, endMin: 1439 })
    expect(dragSelection(23 * 60 + 50, 24 * 60)).toEqual({ startMin: 1425, endMin: 1439 })
    expect(dragSelection(0, 30)).toEqual({ startMin: 0, endMin: 30 })
  })

  it('rejects non-finite input', () => {
    expect(dragSelection(Number.NaN, 600)).toBeNull()
    expect(dragSelection(540, Number.POSITIVE_INFINITY)).toBeNull()
  })
})

describe('dropRangeAt', () => {
  it('snaps the drop point and keeps the drag duration', () => {
    expect(dropRangeAt(542, 60)).toEqual({ startMin: 540, endMin: 600 })
    expect(dropRangeAt(548, 90)).toEqual({ startMin: 555, endMin: 645 })
  })

  it('never creates a range shorter than one snap step', () => {
    expect(dropRangeAt(540, 0)).toEqual({ startMin: 540, endMin: 555 })
    expect(dropRangeAt(540, 5)).toEqual({ startMin: 540, endMin: 555 })
  })

  it('caps the start at 23:45 and the end at 23:59', () => {
    expect(dropRangeAt(23 * 60 + 50, 60)).toEqual({ startMin: 1425, endMin: 1439 })
    expect(dropRangeAt(24 * 60, 15)).toEqual({ startMin: 1425, endMin: 1439 })
  })

  it('treats non-finite input as the snap step', () => {
    expect(dropRangeAt(Number.NaN, 60)).toEqual({ startMin: 0, endMin: 60 })
    expect(dropRangeAt(540, Number.NaN)).toEqual({ startMin: 540, endMin: 555 })
  })
})

describe('moveRangeTo', () => {
  it('keeps the grabbed point stable so the block does not jump on drag start', () => {
    // 10:00–11:00 的块从中间(偏移 30 分钟)抓起,指针仍在 10:30 时占位框不移动。
    expect(moveRangeTo(10 * 60 + 30, 30, 60)).toEqual({ startMin: 10 * 60, endMin: 11 * 60 })
  })

  it('dragging the pointer up moves the block earlier', () => {
    // 指针从 10:30 上移到 10:15,原块开始时间应提前到 09:45 而不是 10:15。
    expect(moveRangeTo(10 * 60 + 15, 30, 60)).toEqual({
      startMin: 9 * 60 + 45,
      endMin: 10 * 60 + 45
    })
  })

  it('treats an invalid or negative grab offset as zero', () => {
    expect(moveRangeTo(10 * 60 + 30, -10, 60)).toEqual({
      startMin: 10 * 60 + 30,
      endMin: 11 * 60 + 30
    })
    expect(moveRangeTo(10 * 60 + 30, Number.NaN, 60)).toEqual({
      startMin: 10 * 60 + 30,
      endMin: 11 * 60 + 30
    })
  })

  it('keeps the grabbed point for a short block rendered with a minimum height', () => {
    // 15 分钟的块可能被最小高度撑到约 30 分钟的视觉高度:抓在下缘也不应该跳。
    expect(moveRangeTo(10 * 60 + 45, 45, 15)).toEqual({
      startMin: 10 * 60,
      endMin: 10 * 60 + 15
    })
  })
})

describe('gridRange', () => {
  it('defaults to 06:00–24:00', () => {
    expect(gridRange([])).toEqual({
      startMin: DEFAULT_GRID_START_MIN,
      endMin: DEFAULT_GRID_END_MIN
    })
  })

  it('expands for early and late slots, rounded to the hour', () => {
    const out = gridRange([
      todo({ plannedStart: '05:30', plannedEnd: '06:30' }),
      todo({ plannedStart: '22:30', plannedEnd: '23:15' })
    ])
    expect(out).toEqual({ startMin: 5 * 60, endMin: 24 * 60 })
  })

  it('always keeps at least one hour', () => {
    expect(gridRange([todo({ plannedStart: '10:00', plannedEnd: '10:15' })])).toEqual({
      startMin: DEFAULT_GRID_START_MIN,
      endMin: DEFAULT_GRID_END_MIN
    })
  })

  it('expands for point intervals such as timed journal entries', () => {
    expect(expandGridRange([{ startMin: 5 * 60 + 10, endMin: 5 * 60 + 10 }])).toEqual({
      startMin: 5 * 60,
      endMin: DEFAULT_GRID_END_MIN
    })
  })
})

describe('gridRangeIncluding', () => {
  it('extends before 06:00 so the current-time line can be drawn', () => {
    expect(gridRangeIncluding([], 2 * 60 + 15)).toEqual({
      startMin: 2 * 60,
      endMin: DEFAULT_GRID_END_MIN
    })
  })

  it('keeps the default range when the minute is already inside it', () => {
    expect(gridRangeIncluding([], 14 * 60)).toEqual({
      startMin: DEFAULT_GRID_START_MIN,
      endMin: DEFAULT_GRID_END_MIN
    })
  })

  it('ignores a missing minute', () => {
    expect(gridRangeIncluding([{ startMin: 9 * 60, endMin: 10 * 60 }], null)).toEqual({
      startMin: DEFAULT_GRID_START_MIN,
      endMin: DEFAULT_GRID_END_MIN
    })
  })

  it('still expands for other intervals', () => {
    expect(gridRangeIncluding([{ startMin: 22 * 60 + 30, endMin: 23 * 60 }], 4 * 60)).toEqual({
      startMin: 4 * 60,
      endMin: DEFAULT_GRID_END_MIN
    })
  })
})
