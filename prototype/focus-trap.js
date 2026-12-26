// Focus preservation & WCAG 2.1 modal focus-trap utilities (Safari 15.4+ compatible)

const FOCUSABLE_SELECTOR = [
  "a[href]",
  "button:not([disabled])",
  "input:not([disabled]):not([type='hidden'])",
  "select:not([disabled])",
  "textarea:not([disabled])",
  "[tabindex]:not([tabindex='-1'])",
].join(",");

/**
 * Capture active element focus, text selection, and scroll position inside `root`
 * before a DOM re-render so form inputs do not lose caret or scroll state.
 * @param {HTMLElement | null} root
 */
export function captureFocusSnapshot(root) {
  if (!root || typeof document === "undefined") return null;
  const active = document.activeElement;
  if (!active || !root.contains(active)) return null;
  if (active.getAttribute("role") === "tab") {
    const tabAttr = Array.from(active.attributes).find((a) => /^data-[a-z0-9-]+-tab$/.test(a.name));
    if (tabAttr) {
      return { tabAttr: tabAttr.name, tabVal: tabAttr.value };
    }
  }
  if (!active.id) return null;
  const tag = active.tagName;
  if (tag !== "INPUT" && tag !== "TEXTAREA" && tag !== "SELECT") return null;
  let selectionStart = null;
  let selectionEnd = null;
  try {
    if (typeof active.selectionStart === "number" && typeof active.selectionEnd === "number") {
      selectionStart = active.selectionStart;
      selectionEnd = active.selectionEnd;
    }
  } catch {
    // Non-text input types (e.g. checkbox, date, number) do not expose selection ranges.
  }
  return {
    id: active.id,
    selectionStart,
    selectionEnd,
    scrollTop: active.scrollTop || 0,
  };
}

/**
 * Restore focus and caret position captured by `captureFocusSnapshot`.
 * @param {ReturnType<typeof captureFocusSnapshot>} snapshot
 */
export function restoreFocusSnapshot(snapshot) {
  if (!snapshot || typeof document === "undefined") return;
  if (snapshot.tabAttr && snapshot.tabVal !== undefined) {
    const selector = `[role="tab"][${snapshot.tabAttr}="${String(snapshot.tabVal).replace(/["\\]/g, "\\$&")}"]`;
    const tabEl = document.querySelector(selector);
    if (tabEl && typeof tabEl.focus === "function") {
      try {
        tabEl.focus({ preventScroll: true });
      } catch {
        tabEl.focus();
      }
    }
    return;
  }
  const el = document.getElementById(snapshot.id);
  if (!el || typeof el.focus !== "function") return;
  try {
    el.focus({ preventScroll: true });
  } catch {
    el.focus();
  }
  if (snapshot.selectionStart !== null && snapshot.selectionEnd !== null) {
    try {
      el.setSelectionRange(snapshot.selectionStart, snapshot.selectionEnd);
    } catch {
      // Ignore input types that reject setSelectionRange.
    }
  }
  if (snapshot.scrollTop) {
    el.scrollTop = snapshot.scrollTop;
  }
}

/**
 * List visible focusable elements inside a container.
 * @param {HTMLElement} container
 * @returns {HTMLElement[]}
 */
export function getFocusableElements(container) {
  if (!container) return [];
  return Array.from(container.querySelectorAll(FOCUSABLE_SELECTOR)).filter(
    (el) => el.offsetParent !== null || el === document.activeElement,
  );
}

/**
 * Trap Tab/Shift+Tab keyboard focus inside a modal/drawer container and restore
 * focus to the previously active trigger element when disposed.
 * @param {HTMLElement} container
 * @param {{ restoreTarget?: HTMLElement | null, onEscape?: () => void }} [options]
 * @returns {() => void}
 */
export function activateModalFocusTrap(container, { restoreTarget = null, onEscape } = {}) {
  if (!container || typeof document === "undefined") return () => {};
  const previousFocus = restoreTarget || (document.activeElement instanceof HTMLElement ? document.activeElement : null);

  const focusables = getFocusableElements(container);
  if (focusables.length > 0 && !container.contains(document.activeElement)) {
    try {
      focusables[0].focus({ preventScroll: true });
    } catch {
      focusables[0].focus();
    }
  }

  const onKeyDown = (e) => {
    if (e.key === "Escape" && typeof onEscape === "function") {
      e.preventDefault();
      onEscape();
      return;
    }
    if (e.key !== "Tab") return;
    const nodes = getFocusableElements(container);
    if (nodes.length === 0) return;
    const first = nodes[0];
    const last = nodes[nodes.length - 1];
    if (e.shiftKey) {
      if (document.activeElement === first || !container.contains(document.activeElement)) {
        e.preventDefault();
        last.focus();
      }
    } else if (document.activeElement === last || !container.contains(document.activeElement)) {
      e.preventDefault();
      first.focus();
    }
  };

  container.addEventListener("keydown", onKeyDown);
  return () => {
    container.removeEventListener("keydown", onKeyDown);
    if (previousFocus && previousFocus.isConnected && typeof previousFocus.focus === "function") {
      try {
        previousFocus.focus({ preventScroll: true });
      } catch {
        previousFocus.focus();
      }
    }
  };
}
