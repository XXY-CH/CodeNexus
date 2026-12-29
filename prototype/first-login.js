import { api } from "./api.js";
import { escapeHtml } from "./data.js";
import { tr } from "./i18n.js";

export async function completeFirstLogin(id, password) {
  const dialog = document.createElement("dialog");
  dialog.className = "first-login-dialog";
  dialog.setAttribute("aria-labelledby", "first-login-title");
  dialog.setAttribute("aria-describedby", "first-login-help");
  dialog.innerHTML = `
    <div class="first-login-dialog__surface">
      <div class="first-login-dialog__head">
        <div class="first-login-dialog__title-group">
          <h1 id="first-login-title">${escapeHtml(tr("首次登录，请修改密码"))}</h1>
          <span class="cell-code first-login-dialog__account">@${escapeHtml(id)}</span>
        </div>
        <button class="btn btn--quiet btn--sm" type="button" data-first-login-close aria-label="${escapeHtml(tr("取消"))}">✕</button>
      </div>
      <form class="first-login-dialog__body" novalidate>
        <p id="first-login-help" class="form-help">${escapeHtml(tr("当前账号使用临时初始密码，请设置与临时密码不同的新密码（8 至 1024 字节）。"))}</p>
        <div class="api-banner api-banner--error" role="alert" aria-live="assertive" id="first-login-error" hidden></div>
        <div class="form-field">
          <div class="first-login-dialog__label-row">
            <label for="first-login-new">${escapeHtml(tr("新密码"))}</label>
            <button class="btn btn--quiet btn--sm first-login-dialog__toggle" type="button" data-toggle-pw-vis aria-pressed="false">${escapeHtml(tr("显示密码"))}</button>
          </div>
          <input id="first-login-new" class="field-input" name="new_password" type="password" autocomplete="new-password" enterkeyhint="next" aria-describedby="first-login-help" required autofocus>
        </div>
        <div class="form-field">
          <label for="first-login-confirm">${escapeHtml(tr("确认新密码"))}</label>
          <input id="first-login-confirm" class="field-input" name="confirm_password" type="password" autocomplete="new-password" enterkeyhint="done" required>
        </div>
        <div class="first-login-dialog__actions">
          <button class="btn btn--quiet" type="button" data-first-login-cancel>${escapeHtml(tr("取消"))}</button>
          <button class="btn btn--primary" type="submit" data-first-login-submit>${escapeHtml(tr("修改密码并登录"))}</button>
        </div>
      </form>
    </div>`;

  const form = dialog.querySelector("form");
  const errorBox = dialog.querySelector("#first-login-error");
  const newInput = dialog.querySelector("#first-login-new");
  const confirmInput = dialog.querySelector("#first-login-confirm");
  const toggleBtn = dialog.querySelector("[data-toggle-pw-vis]");
  const submitBtn = dialog.querySelector("[data-first-login-submit]");
  const cancelBtn = dialog.querySelector("[data-first-login-cancel]");
  const closeBtn = dialog.querySelector("[data-first-login-close]");

  let busy = false;
  let succeeded = false;

  const setError = (message, invalidField = null) => {
    if (!message) {
      errorBox.textContent = "";
      errorBox.hidden = true;
      newInput.removeAttribute("aria-invalid");
      confirmInput.removeAttribute("aria-invalid");
      return;
    }
    errorBox.textContent = tr(message);
    errorBox.hidden = false;
    newInput.removeAttribute("aria-invalid");
    confirmInput.removeAttribute("aria-invalid");
    if (invalidField) {
      invalidField.setAttribute("aria-invalid", "true");
      invalidField.focus();
    }
  };

  const setBusy = (nextBusy) => {
    busy = nextBusy;
    submitBtn.disabled = nextBusy;
    cancelBtn.disabled = nextBusy;
    closeBtn.disabled = nextBusy;
    if (nextBusy) {
      submitBtn.setAttribute("aria-busy", "true");
      submitBtn.textContent = tr("提交中…");
    } else {
      submitBtn.removeAttribute("aria-busy");
      submitBtn.textContent = tr("修改密码并登录");
    }
  };

  const dismiss = () => {
    if (!busy) dialog.close("cancel");
  };

  cancelBtn.addEventListener("click", dismiss);
  closeBtn.addEventListener("click", dismiss);
  dialog.addEventListener("cancel", (event) => {
    if (busy) event.preventDefault();
  });

  toggleBtn.addEventListener("click", () => {
    const visible = toggleBtn.getAttribute("aria-pressed") === "true";
    const nextVisible = !visible;
    const nextType = nextVisible ? "text" : "password";
    newInput.type = nextType;
    confirmInput.type = nextType;
    toggleBtn.setAttribute("aria-pressed", String(nextVisible));
    toggleBtn.textContent = tr(nextVisible ? "隐藏密码" : "显示密码");
  });

  const clearOnInput = () => {
    if (!errorBox.hidden) setError("");
  };
  newInput.addEventListener("input", clearOnInput);
  confirmInput.addEventListener("input", clearOnInput);

  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    event.stopPropagation();
    if (busy) return;
    const next = newInput.value;
    const bytes = new TextEncoder().encode(next).length;
    if (bytes < 8 || bytes > 1024 || next === password) {
      setError("请输入与临时密码不同的 8 至 1024 字节新密码。", newInput);
      return;
    }
    if (next !== confirmInput.value) {
      setError("两次输入的密码不一致。", confirmInput);
      return;
    }
    setError("");
    setBusy(true);
    try {
      await api("/v2/browser/session", {
        method: "POST",
        json: { id, password, new_password: next },
      });
      succeeded = true;
      dialog.close("submit");
    } catch (err) {
      setBusy(false);
      setError(err?.userMessage || err?.message || "请求失败，请稍后重试。", newInput);
    }
  });

  document.body.append(dialog);
  try {
    const closed = new Promise((resolve) => {
      dialog.addEventListener("close", () => {
        dialog.returnValue = "";
        resolve();
      }, { once: true });
    });
    dialog.showModal();
    await closed;
    return succeeded;
  } finally {
    form.reset();
    dialog.remove();
  }
}
