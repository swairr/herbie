import { describe, it, expect } from 'vitest'
import {
  splitLinks,
  groupItems,
  isComposingKeyboardEvent,
  isActivationKey,
  isJournalDraftDirty,
  isQuickCreateShortcut,
  journalHead,
  shouldHideOnEscape,
  type JournalDraft
} from '../src/renderer/src/utils'
import type { JournalEntry, Todo } from '@shared/types'

function make(partial: Partial<Todo>): Todo {
  return {
    id: 'x',
    title: 'T',
    detail: '',
    createdAt: '2026-08-03T00:00:00Z',
    updatedAt: '2026-08-03T00:00:00Z',
    completedAt: null,
    deletedAt: null,
    sortOrder: 0,
    plannedDate: null,
    plannedStart: null,
    plannedEnd: null,
    ...partial
  }
}

describe('splitLinks', () => {
  it('returns a single text segment when no url', () => {
    expect(splitLinks('plain text')).toEqual([{ type: 'text', value: 'plain text' }])
  })

  it('splits a leading url', () => {
    expect(splitLinks('https://a.b/x rest')).toEqual([
      { type: 'url', value: 'https://a.b/x' },
      { type: 'text', value: ' rest' }
    ])
  })

  it('splits a trailing url', () => {
    expect(splitLinks('see https://a.b')).toEqual([
      { type: 'text', value: 'see ' },
      { type: 'url', value: 'https://a.b' }
    ])
  })

  it('handles multiple urls', () => {
    const segs = splitLinks('a https://1.io b http://2.io c')
    expect(segs).toEqual([
      { type: 'text', value: 'a ' },
      { type: 'url', value: 'https://1.io' },
      { type: 'text', value: ' b ' },
      { type: 'url', value: 'http://2.io' },
      { type: 'text', value: ' c' }
    ])
  })

  it('returns empty array for empty string', () => {
    expect(splitLinks('')).toEqual([])
  })

  it('does not treat bare text as url', () => {
    expect(splitLinks('foo bar')).toHaveLength(1)
  })
})

describe('groupItems', () => {
  it('separates pending and done', () => {
    const g = groupItems([
      make({ id: 'p1' }),
      make({ id: 'd1', completedAt: '2026-08-03T01:00:00Z' }),
      make({ id: 'p2' })
    ])
    expect(g.pending.map((t) => t.id)).toEqual(['p1', 'p2'])
    expect(g.done.map((t) => t.id)).toEqual(['d1'])
  })

  it('excludes soft-deleted from both groups', () => {
    const g = groupItems([
      make({ id: 'del', deletedAt: '2026-08-03T01:00:00Z' }),
      make({ id: 'p' })
    ])
    expect(g.pending).toHaveLength(1)
    expect(g.done).toHaveLength(0)
  })

  it('handles empty input', () => {
    expect(groupItems([])).toEqual({ pending: [], done: [] })
  })
})

describe('isComposingKeyboardEvent', () => {
  it('treats active IME composition as composing', () => {
    expect(isComposingKeyboardEvent({ isComposing: true, keyCode: 13 })).toBe(true)
  })

  it('treats legacy keyCode 229 as composing', () => {
    expect(isComposingKeyboardEvent({ isComposing: false, keyCode: 229 })).toBe(true)
  })

  it('passes normal key events through', () => {
    expect(isComposingKeyboardEvent({ isComposing: false, keyCode: 13 })).toBe(false)
    expect(isComposingKeyboardEvent({})).toBe(false)
  })
})

describe('isJournalDraftDirty', () => {
  function draft(partial: Partial<JournalDraft> = {}): JournalDraft {
    return { title: '', body: '', date: '2026-12-13', useTime: false, time: '', ...partial }
  }

  function original(
    partial: Partial<Pick<JournalEntry, 'title' | 'body' | 'date' | 'time'>> = {}
  ): Pick<JournalEntry, 'title' | 'body' | 'date' | 'time'> {
    return { title: null, body: '', date: '2026-12-13', time: null, ...partial }
  }

  it('treats an untouched new or existing draft as clean', () => {
    expect(isJournalDraftDirty(draft(), null, '2026-12-13')).toBe(false)
    expect(
      isJournalDraftDirty(draft({ body: 'body' }), original({ body: 'body' }), '2026-12-13')
    ).toBe(false)
    expect(isJournalDraftDirty(draft({ title: '' }), original({ title: null }), '2026-12-13')).toBe(
      false
    )
  })

  it('detects edits to title, body, date and default date', () => {
    expect(isJournalDraftDirty(draft({ body: 'new' }), null, '2026-12-13')).toBe(true)
    expect(isJournalDraftDirty(draft({ date: '2026-12-14' }), null, '2026-12-13')).toBe(true)
    expect(
      isJournalDraftDirty(draft({ body: 'changed' }), original({ body: 'body' }), '2026-12-13')
    ).toBe(true)
    expect(isJournalDraftDirty(draft({ title: 'T' }), original({ title: 'T' }), '2026-12-13')).toBe(
      false
    )
    expect(
      isJournalDraftDirty(draft({ title: 'T2' }), original({ title: 'T' }), '2026-12-13')
    ).toBe(true)
  })

  it('compares time only when it is enabled', () => {
    expect(
      isJournalDraftDirty(
        draft({ useTime: true, time: '09:00' }),
        original({ time: '09:00' }),
        '2026-12-13'
      )
    ).toBe(false)
    expect(
      isJournalDraftDirty(
        draft({ useTime: true, time: '10:00' }),
        original({ time: '09:00' }),
        '2026-12-13'
      )
    ).toBe(true)
    expect(
      isJournalDraftDirty(
        draft({ useTime: false, time: '09:00' }),
        original({ time: '09:00' }),
        '2026-12-13'
      )
    ).toBe(true)
    expect(
      isJournalDraftDirty(
        draft({ useTime: false, time: '09:00' }),
        original({ time: null }),
        '2026-12-13'
      )
    ).toBe(false)
    expect(
      isJournalDraftDirty(
        draft({ useTime: true, time: '09:00' }),
        original({ time: null }),
        '2026-12-13'
      )
    ).toBe(true)
  })
})

describe('journalHead', () => {
  it('prefers a trimmed title', () => {
    expect(journalHead({ title: '  Meeting  ', body: 'body' })).toBe('Meeting')
  })

  it('falls back to the first body line', () => {
    expect(journalHead({ title: null, body: 'first\nsecond' })).toBe('first')
  })

  it('uses a placeholder when empty', () => {
    expect(journalHead({ title: '   ', body: '\nsecond' })).toBe('(无内容)')
  })
})

describe('isActivationKey', () => {
  it('accepts Enter and Space', () => {
    expect(isActivationKey({ key: 'Enter' })).toBe(true)
    expect(isActivationKey({ key: ' ' })).toBe(true)
  })

  it('ignores other keys and IME composition', () => {
    expect(isActivationKey({ key: 'Escape' })).toBe(false)
    expect(isActivationKey({ key: 'Enter', isComposing: true })).toBe(false)
    expect(isActivationKey({ key: ' ', keyCode: 229 })).toBe(false)
  })
})

describe('shouldHideOnEscape', () => {
  it('hides on a plain Escape', () => {
    expect(shouldHideOnEscape({ key: 'Escape' })).toBe(true)
  })

  it('does not hide for other keys or active IME composition', () => {
    expect(shouldHideOnEscape({ key: 'Enter' })).toBe(false)
    expect(shouldHideOnEscape({ key: 'Escape', isComposing: true })).toBe(false)
    expect(shouldHideOnEscape({ key: 'Escape', keyCode: 229 })).toBe(false)
  })

  it('lets inner dialogs or inline editors consume Escape first', () => {
    expect(shouldHideOnEscape({ key: 'Escape', defaultPrevented: true })).toBe(false)
  })
})

describe('isQuickCreateShortcut', () => {
  it('accepts a plain Ctrl+N (case-insensitive)', () => {
    expect(isQuickCreateShortcut({ key: 'n', ctrlKey: true })).toBe(true)
    expect(isQuickCreateShortcut({ key: 'N', ctrlKey: true })).toBe(true)
  })

  it('rejects N without Ctrl or with extra modifiers', () => {
    expect(isQuickCreateShortcut({ key: 'n', ctrlKey: false })).toBe(false)
    expect(isQuickCreateShortcut({ key: 'n', ctrlKey: true, shiftKey: true })).toBe(false)
    expect(isQuickCreateShortcut({ key: 'n', ctrlKey: true, altKey: true })).toBe(false)
    expect(isQuickCreateShortcut({ key: 'n', ctrlKey: true, metaKey: true })).toBe(false)
  })

  it('rejects other keys, IME composition and consumed events', () => {
    expect(isQuickCreateShortcut({ key: 'm', ctrlKey: true })).toBe(false)
    expect(isQuickCreateShortcut({ key: 'n', ctrlKey: true, isComposing: true })).toBe(false)
    expect(isQuickCreateShortcut({ key: 'n', ctrlKey: true, keyCode: 229 })).toBe(false)
    expect(isQuickCreateShortcut({ key: 'n', ctrlKey: true, defaultPrevented: true })).toBe(false)
  })
})
