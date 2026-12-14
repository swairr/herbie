<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, ref } from 'vue'

// 共享弹层:统一 Esc 关闭、遮罩点击、初始焦点、Tab 焦点陷阱与关闭后焦点恢复。
// 各编辑器只负责内容与按钮行为,不再各自复制 overlay/modal 样式。
// `beforeClose` 允许调用方拦截关闭(如日志编辑器未保存修改的二次确认)。
const props = withDefaults(
  defineProps<{
    title: string
    width?: string
    beforeClose?: (() => boolean) | null
  }>(),
  {
    width: '420px',
    beforeClose: null
  }
)

const emit = defineEmits<{
  (e: 'close'): void
}>()

const modalEl = ref<HTMLElement | null>(null)
let previouslyFocused: HTMLElement | null = null

const FOCUSABLE =
  'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])'

function focusables(): HTMLElement[] {
  const root = modalEl.value
  if (!root) return []
  return Array.from(root.querySelectorAll<HTMLElement>(FOCUSABLE))
}

/** 所有关闭入口(Esc / 遮罩)都先经过拦截器;返回 false 时保留弹层。 */
function requestClose(): void {
  if (props.beforeClose && props.beforeClose() === false) return
  emit('close')
}

function onKeydown(e: KeyboardEvent): void {
  // 输入法组合中的 Esc 属于 IME,不关闭弹层。
  if (e.key === 'Escape' && !e.isComposing) {
    e.preventDefault()
    e.stopPropagation()
    requestClose()
    return
  }
  if (e.key !== 'Tab') return
  const list = focusables()
  const root = modalEl.value
  if (!root) return
  if (list.length === 0) {
    e.preventDefault()
    root.focus()
    return
  }
  const first = list[0]
  const last = list[list.length - 1]
  const active = document.activeElement
  if (e.shiftKey && (active === first || active === root)) {
    e.preventDefault()
    last.focus()
  } else if (!e.shiftKey && active === last) {
    e.preventDefault()
    first.focus()
  }
}

onMounted(async () => {
  previouslyFocused = document.activeElement instanceof HTMLElement ? document.activeElement : null
  await nextTick()
  ;(focusables()[0] ?? modalEl.value)?.focus()
})

onBeforeUnmount(() => {
  if (previouslyFocused?.isConnected) previouslyFocused.focus()
})
</script>

<template>
  <div class="overlay" @click.self="requestClose">
    <div
      ref="modalEl"
      class="modal"
      role="dialog"
      aria-modal="true"
      :aria-label="props.title"
      tabindex="-1"
      :style="{ width: props.width }"
      @keydown="onKeydown"
    >
      <h3 class="modal-title">{{ props.title }}</h3>
      <slot />
    </div>
  </div>
</template>

<style scoped>
.overlay {
  position: fixed;
  inset: 0;
  background: rgba(0, 0, 0, 0.5);
  display: flex;
  align-items: center;
  justify-content: center;
  z-index: 50;
}
.modal {
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 10px;
  padding: 16px;
  max-width: 92vw;
  max-height: 88vh;
  overflow: auto;
  display: flex;
  flex-direction: column;
  gap: 12px;
  outline: none;
}
.modal-title {
  margin: 0;
  font-size: 15px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
</style>
