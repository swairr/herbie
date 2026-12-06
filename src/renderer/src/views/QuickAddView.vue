<script setup lang="ts">
import { computed, onMounted, onBeforeUnmount, ref } from 'vue'
import { parseLabels } from '@shared/labels'
import { useAddTodo } from '../composables/useAddTodo'
import { isComposingKeyboardEvent } from '../utils'

const title = ref('')
const titleInput = ref<HTMLInputElement | null>(null)
const detail = ref('')
const detailInput = ref<HTMLTextAreaElement | null>(null)
const confirmMsg = ref('')
const errorMsg = ref('')
const clipboardHint = ref('')
const titlePlaceholder = computed(() =>
  clipboardHint.value ? `剪贴板：${clipboardHint.value}（Tab 填入）` : '输入标题，Enter 提交'
)
const dirty = ref(false)
let errorTimer: ReturnType<typeof setTimeout> | undefined

function showError(e: unknown): void {
  errorMsg.value = e instanceof Error ? e.message : String(e)
  if (errorTimer) clearTimeout(errorTimer)
  errorTimer = setTimeout(() => (errorMsg.value = ''), 5000)
}
const { shaking, submit: submitTodo } = useAddTodo(title, detail)

function markDirty(): void {
  dirty.value = true
}

async function flushDraft(hideAfter = false): Promise<void> {
  try {
    if (dirty.value) {
      const draft = JSON.stringify({ t: title.value, d: detail.value })
      await window.api.settings.set('draft', draft)
    }
    dirty.value = false
    if (hideAfter) await window.api.window.quickAddHide()
  } catch (e) {
    showError(e)
  }
}

async function wake(): Promise<void> {
  clipboardHint.value = ''
  const raw = await window.api.settings.get('draft')
  if (raw) {
    try {
      const obj = JSON.parse(raw)
      title.value = obj.t ?? ''
      detail.value = obj.d ?? ''
    } catch {
      title.value = ''
      detail.value = ''
    }
  } else {
    title.value = ''
    detail.value = ''
  }

  // 需求:剪贴板内容显示为 title 的 placeholder,首次 Tab 才填入,避免回车误建。
  if (!title.value.trim()) {
    try {
      const clip = await window.api.clipboard.readText()
      if (clip.trim()) clipboardHint.value = clip.trim().slice(0, 200)
    } catch {
      clipboardHint.value = ''
    }
  }
  dirty.value = false
  focusTitle(false)
}

function onTitleInput(): void {
  markDirty()
  if (title.value.trim()) clipboardHint.value = ''
}

function focusTitle(selectAll = false): void {
  const attempt = (remaining = 10): void => {
    const el = titleInput.value
    if (!el) return

    window.focus()
    el.focus({ preventScroll: true })
    if (selectAll) el.select()
    if (document.activeElement !== el && remaining > 0) {
      setTimeout(() => attempt(remaining - 1), 16)
    }
  }

  setTimeout(() => attempt(), 0)
}

function onTitleKeydown(e: KeyboardEvent): void {
  if (isComposingKeyboardEvent(e)) return
  if (e.key === 'Enter') {
    e.preventDefault()
    void onSubmit()
  } else if (e.key === 'Tab') {
    e.preventDefault()
    if (clipboardHint.value && !title.value.trim()) {
      title.value = clipboardHint.value
      clipboardHint.value = ''
      dirty.value = true
      titleInput.value?.focus()
      titleInput.value?.select()
      return
    }
    detailInput.value?.focus()
  }
}

function onDetailKeydown(e: KeyboardEvent): void {
  if (isComposingKeyboardEvent(e)) return
  if (e.key === 'Enter' && !e.shiftKey) {
    e.preventDefault()
    void onSubmit()
  }
}

async function onSubmit(): Promise<void> {
  try {
    const created = await submitTodo()
    if (!created) return
    dirty.value = false
    clipboardHint.value = ''
    await window.api.settings.set('draft', '')
    confirmMsg.value = '已添加'
    setTimeout(() => {
      confirmMsg.value = ''
      void window.api.window.quickAddHide()
    }, 600)
  } catch (e) {
    showError(e)
  }
}

async function onEsc(): Promise<void> {
  await flushDraft(true)
}

function onKeydown(e: KeyboardEvent): void {
  if (isComposingKeyboardEvent(e)) return
  if (e.key === 'Escape') {
    e.preventDefault()
    void onEsc()
  }
}

function parsedLabels(): string[] {
  return parseLabels(detail.value)
}

function onShow(): void {
  void wake()
}
function onHide(): void {
  // hide 事件到达时窗口已经收起,只补存草稿;再次 hide 会造成多余 IPC。
  void flushDraft(false)
}
/** 需求:失焦自动收起并保留草稿。 */
function onBlur(): void {
  void flushDraft(true)
}

let detachShow: () => void = () => {}
let detachHide: () => void = () => {}
let detachBlur: () => void = () => {}

onMounted(() => {
  void wake()
  window.addEventListener('keydown', onKeydown)
  window.addEventListener('blur', onBlur)
  detachShow = window.api.quickadd.onShow(onShow)
  detachHide = window.api.quickadd.onHide(onHide)
  detachBlur = window.api.quickadd.onBlur(onBlur)
})

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onKeydown)
  window.removeEventListener('blur', onBlur)
  detachShow()
  detachHide()
  detachBlur()
  if (errorTimer) clearTimeout(errorTimer)
})
</script>

<template>
  <div class="qa" :class="{ shake: shaking }">
    <input
      ref="titleInput"
      id="qa-title"
      autofocus
      v-model="title"
      spellcheck="false"
      :placeholder="titlePlaceholder"
      @input="onTitleInput"
      @keydown="onTitleKeydown"
    />
    <textarea
      ref="detailInput"
      id="qa-detail"
      v-model="detail"
      spellcheck="false"
      rows="3"
      placeholder="详情（#标签 自动识别）"
      @input="markDirty"
      @keydown="onDetailKeydown"
    ></textarea>
    <div class="footer">
      <span v-if="parsedLabels().length" class="labels">#{{ parsedLabels().join(' #') }}</span>
      <span v-if="errorMsg" class="footer-error">{{ errorMsg }}</span>
      <span v-else-if="confirmMsg" class="ok">{{ confirmMsg }}</span>
      <span v-else class="hint">Enter 提交 · Shift+Enter 换行 · Esc 收起 · 失焦自收起</span>
    </div>
  </div>
</template>

<style scoped>
.qa {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 12px;
  height: 100vh;
  background: var(--bg);
  -webkit-app-region: drag;
}
.qa input,
.qa textarea {
  -webkit-app-region: no-drag;
}
.footer {
  font-size: 11px;
  color: var(--muted);
  display: flex;
  justify-content: space-between;
}
.labels {
  color: var(--accent);
}
.ok {
  color: var(--done);
}
.footer-error {
  color: var(--danger);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.qa.shake {
  animation: shake 0.4s;
}
@keyframes shake {
  0%,
  100% {
    transform: translateX(0);
  }
  25% {
    transform: translateX(-6px);
  }
  75% {
    transform: translateX(6px);
  }
}
</style>
