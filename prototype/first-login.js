import { api } from "./api.js";

export async function completeFirstLogin(id, password) {
  const dialog = document.createElement("dialog");
  dialog.setAttribute("aria-labelledby", "first-login-title");
  dialog.style.cssText = `
    margin:auto; border:0; border-radius:var(--radius-panel); padding:24px;
    width:min(390px,92vw); color:var(--color-ink); background:var(--color-paper);
  `;
  dialog.innerHTML = `
    <form method="dialog" style="display:grid;gap:14px">
      <h2 id="first-login-title">首次登录，请修改密码</h2>
      <p class="form-help">请设置与临时密码不同的新密码，长度为 8 至 1024 字节。</p>
      <label class="form-field">新密码
        <input class="field-input" name="new_password" type="password" autocomplete="new-password" required autofocus>
      </label>
      <label class="form-field">确认新密码
        <input class="field-input" name="confirm_password" type="password" autocomplete="new-password" required>
      </label>
      <div role="alert" hidden></div>
      <button class="btn btn--primary" type="submit">修改密码并登录</button>
      <button class="btn btn--quiet" type="button">取消</button>
    </form>`;
  const form = dialog.querySelector("form");
  const error = dialog.querySelector('[role="alert"]');
  form.querySelector('[type="button"]').onclick = () => dialog.close();
  form.onsubmit = (event) => {
    event.preventDefault();
    event.stopPropagation();
    const next = form.elements.new_password.value;
    const bytes = new TextEncoder().encode(next).length;
    if (bytes < 8 || bytes > 1024 || next === password) {
      error.textContent = "请输入与临时密码不同的 8 至 1024 字节新密码。";
    } else if (next !== form.elements.confirm_password.value) {
      error.textContent = "两次输入的密码不一致。";
    } else {
      dialog.close("submit");
      return;
    }
    error.hidden = false;
  };
  document.body.append(dialog);
  try {
    const closed = new Promise((resolve) => dialog.addEventListener("close", resolve, { once: true }));
    dialog.showModal();
    await closed;
    if (dialog.returnValue !== "submit") return false;
    await api("/v2/browser/session", {
      method: "POST",
      json: { id, password, new_password: form.elements.new_password.value },
    });
    return true;
  } finally {
    form.reset();
    dialog.remove();
  }
}
