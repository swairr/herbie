import { describe, it, expect } from 'vitest'
import {
  groupByDate,
  monthGrid,
  monthLabel,
  MONTH_GRID_DAYS,
  shiftMonth,
  startOfMonth,
  visibleSlice
} from '@shared/journal-calendar'

describe('journal calendar', () => {
  it('finds the first day of a month', () => {
    expect(startOfMonth('2026-12-13')).toBe('2026-12-01')
    expect(startOfMonth('bad')).toBe('bad')
  })

  it('labels a month', () => {
    expect(monthLabel('2026-12-13')).toBe('2026年12月')
    expect(monthLabel('bad')).toBe('bad')
  })

  it('builds a 6x7 Monday-first month grid with adjacent-month padding', () => {
    const cells = monthGrid('2026-12-13')
    expect(cells).toHaveLength(MONTH_GRID_DAYS)
    expect(cells[0]).toEqual({ date: '2026-11-30', inMonth: false })
    expect(cells[1]).toEqual({ date: '2026-12-01', inMonth: true })
    expect(cells[41]).toEqual({ date: '2027-01-10', inMonth: false })
    expect(cells.filter((c) => c.inMonth)).toHaveLength(31)
  })

  it('returns an empty grid for malformed input', () => {
    expect(monthGrid('bad')).toEqual([])
    expect(monthGrid('2026-02-30')).toEqual([])
  })

  it('shifts months while clamping to the target month length', () => {
    expect(shiftMonth('2026-01-31', 1)).toBe('2026-02-28')
    expect(shiftMonth('2024-01-31', 1)).toBe('2024-02-29')
    expect(shiftMonth('2026-03-31', -1)).toBe('2026-02-28')
    expect(shiftMonth('2026-12-15', 1)).toBe('2027-01-15')
    expect(shiftMonth('bad', 1)).toBe('bad')
  })

  it('groups entries by date preserving order', () => {
    const grouped = groupByDate([
      { id: 'a', date: '2026-12-01' },
      { id: 'b', date: '2026-12-02' },
      { id: 'c', date: '2026-12-01' }
    ])
    expect(grouped['2026-12-01'].map((e) => e.id)).toEqual(['a', 'c'])
    expect(grouped['2026-12-02'].map((e) => e.id)).toEqual(['b'])
  })

  it('slices visible entries and reports the hidden count', () => {
    const items = [1, 2, 3, 4]
    expect(visibleSlice(items, 2)).toEqual({ visible: [1, 2], hidden: 2 })
    expect(visibleSlice(items, 10)).toEqual({ visible: items, hidden: 0 })
    expect(visibleSlice(items, 0)).toEqual({ visible: [], hidden: 4 })
  })
})
