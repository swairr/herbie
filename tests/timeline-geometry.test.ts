import { describe, it, expect } from 'vitest'
import {
  MAX_PX_PER_MIN,
  MIN_ACTUAL_BLOCK_PX,
  MIN_BLOCK_PX,
  MIN_PX_PER_MIN,
  PX_PER_MIN,
  clampPxPerMin,
  gridHeight,
  heightFor,
  laneStyle,
  planActualLabel,
  topFor,
  zoomedPxPerMin
} from '../src/renderer/src/timeline-geometry'

const RANGE = { startMin: 6 * 60, endMin: 24 * 60 }

describe('timeline zoom', () => {
  it('clamps the scale to the allowed range', () => {
    expect(clampPxPerMin(MIN_PX_PER_MIN)).toBe(MIN_PX_PER_MIN)
    expect(clampPxPerMin(MAX_PX_PER_MIN)).toBe(MAX_PX_PER_MIN)
    expect(clampPxPerMin(PX_PER_MIN)).toBe(PX_PER_MIN)
    expect(clampPxPerMin(0)).toBe(MIN_PX_PER_MIN)
    expect(clampPxPerMin(99)).toBe(MAX_PX_PER_MIN)
  })

  it('zooms in on wheel up and out on wheel down', () => {
    expect(zoomedPxPerMin(PX_PER_MIN, -100)).toBeGreaterThan(PX_PER_MIN)
    expect(zoomedPxPerMin(PX_PER_MIN, 100)).toBeLessThan(PX_PER_MIN)
    expect(zoomedPxPerMin(PX_PER_MIN, 0)).toBe(PX_PER_MIN)
  })

  it('cannot zoom past the allowed bounds', () => {
    expect(zoomedPxPerMin(PX_PER_MIN, -100000)).toBe(MAX_PX_PER_MIN)
    expect(zoomedPxPerMin(PX_PER_MIN, 100000)).toBe(MIN_PX_PER_MIN)
  })
})

describe('timeline geometry', () => {
  it('scales grid height, offsets and block heights with pxPerMin', () => {
    expect(gridHeight(RANGE, PX_PER_MIN)).toBe(1080 * PX_PER_MIN)
    expect(gridHeight(RANGE, 1.6)).toBe(1080 * 1.6)
    expect(topFor(7 * 60, RANGE, 2)).toBe(120)
    expect(heightFor(10 * 60, 11 * 60, RANGE, 2)).toBe(120)
  })

  it('keeps short blocks readable with the minimum height', () => {
    expect(heightFor(10 * 60, 10 * 60 + 15, RANGE, 0.4)).toBe(MIN_BLOCK_PX)
    expect(heightFor(10 * 60, 10 * 60 + 15, RANGE, 2.4)).toBeGreaterThan(MIN_BLOCK_PX)
    expect(MIN_ACTUAL_BLOCK_PX).toBeGreaterThanOrEqual(MIN_BLOCK_PX)
  })

  it('splits overlapping blocks into equal lanes', () => {
    expect(laneStyle(0, 2)).toEqual({ left: 'calc(0% + 2px)', width: 'calc(50% - 4px)' })
    expect(laneStyle(1, 2)).toEqual({ left: 'calc(50% + 2px)', width: 'calc(50% - 4px)' })
  })

  it('formats planned vs actual duration', () => {
    expect(planActualLabel(60 * 60000, 0)).toBe('计划 1h')
    expect(planActualLabel(60 * 60000, 30 * 60000)).toBe('计划 1h · 实际 30m')
  })
})
