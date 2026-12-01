import React, { useEffect, useRef, useState } from "react";
import { postJson } from "../transport.js";
import { date } from "../view.js";

const endpoint = "/api/codex/messages";
const states = { waiting: "等待额度", sending: "正在发送", sent: "已发送", attention: "需要检查", cancelled: "已取消" };
const maxImageBytes = 6 * 1024 * 1024;

function readImage(file) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(reader.result);
    reader.onerror = () => reject(new Error("读取图片失败，请重新选择。"));
    reader.readAsDataURL(file);
  });
}

function ImageAttachment({ file, remove }) {
  const [url, setUrl] = useState("");
  useEffect(() => {
    const preview = URL.createObjectURL(file);
    setUrl(preview);
    return () => URL.revokeObjectURL(preview);
  }, [file]);

  return <li>
    {url && <img src={url} alt="" />}
    <span title={file.name}>{file.name}</span>
    <button type="button" className="button" onClick={remove} aria-label={`移除 ${file.name}`}>移除</button>
  </li>;
}

export function DeferredMessages({ token, quota, messages, sessions }) {
  const [open, setOpen] = useState(false);
  const [attachments, setAttachments] = useState([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [receipt, setReceipt] = useState("");
  // Retain the same key on a network retry, including an acknowledgement lost
  // after the daemon already persisted the message. Editing starts a new draft.
  const key = useRef(null);
  const workspaces = [...new Set(sessions.map((s) => s.cwd).filter(Boolean))];

  function edited() {
    key.current = null;
    setReceipt("");
    setError("");
  }

  function attach(files) {
    if (!files.length || busy) return;
    if (files.some((file) => !["image/png", "image/jpeg", "image/webp"].includes(file.type))) {
      setError("请选择 PNG、JPEG 或 WebP 图片。");
      return;
    }
    const next = [...attachments, ...files.map((file) => ({ id: crypto.randomUUID(), file }))];
    if (next.length > 4 || next.reduce((sum, item) => sum + item.file.size, 0) > maxImageBytes) {
      setError("最多可附 4 张图片，合计上限为 6 MiB。");
      return;
    }
    edited();
    setAttachments(next);
  }

  function paste(event) {
    const files = [...event.clipboardData.files].filter((file) => file.type.startsWith("image/"));
    if (!files.length) return;
    if (!event.clipboardData.getData("text/plain")) event.preventDefault();
    attach(files);
  }

  async function submit(event) {
    event.preventDefault();
    const form = event.currentTarget;
    const fields = new FormData(form);
    setBusy(true);
    setError("");
    setReceipt("");
    try {
      key.current ??= { id: crypto.randomUUID(), account_id: quota.account_id };
      await postJson(endpoint, {
        ...key.current, cwd: fields.get("cwd").trim(), goal: fields.get("mode") === "goal",
        prompt: fields.get("prompt"), images: await Promise.all(attachments.map(({ file }) => readImage(file))),
      }, token);
      key.current = null;
      form.reset();
      setAttachments([]);
      setOpen(false);
      setReceipt("消息已加入发送队列。");
    } catch (e) {
      setError(e.message);
    } finally {
      setBusy(false);
    }
  }

  async function cancel(id) {
    setBusy(true);
    setError("");
    setReceipt("");
    try {
      await postJson(`${endpoint}/${encodeURIComponent(id)}/cancel`, {}, token);
    } catch (e) {
      setError(e.message);
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="panel deferred-messages" aria-label="延迟发送">
      <div className="section-heading">
        <h2>延迟发送</h2>
        <button className="button" disabled={busy} aria-expanded={open} onClick={() => setOpen(!open)}>
          {open ? "收起" : "新建消息"}
        </button>
      </div>
      <div className="deferred-body">
        <form hidden={!open} onSubmit={submit} onPaste={paste}>
          <fieldset disabled={busy}>
            <label>工作目录<input onChange={edited} name="cwd" list="codex-workspaces" placeholder="选择或输入绝对路径" required /></label>
            <datalist id="codex-workspaces">{workspaces.map((cwd) => <option key={cwd} value={cwd} />)}</datalist>
            <label>会话模式<select onChange={edited} name="mode"><option value="normal">普通聊天</option><option value="goal">Goal</option></select></label>
            <label className="full">任务内容<textarea onChange={edited} name="prompt" rows="4" placeholder="描述任务及期望结果" required /></label>
            <label className="full">图片（可选择或粘贴，最多 4 张，合计 6 MiB）
              <input name="images" type="file" accept="image/png,image/jpeg,image/webp" multiple onChange={(event) => {
                attach([...event.target.files]);
                event.target.value = "";
              }} />
            </label>
            {attachments.length > 0 && <ul className="draft-images full" aria-label="已添加的图片">
              {attachments.map(({ id, file }) => <ImageAttachment key={id} file={file} remove={() => {
                edited();
                setAttachments(attachments.filter((item) => item.id !== id));
              }} />)}
            </ul>}
            <div className="deferred-submit full">
              <button className="button primary" disabled={!quota?.account_id} type="submit">加入队列</button>
              <small className="muted">{quota?.account_id ? "确认当前账户额度可用后，在所选目录新建聊天并发送。" : "正在等待 Codex 提供账户信息。"}</small>
            </div>
          </fieldset>
        </form>
        {error && <p className="notice" role="alert">{error}</p>}
        {receipt && <p className="small" role="status">{receipt}</p>}
        {!messages.length && !open && <p className="muted small">可提前准备任务和图片，额度恢复后自动发送到新聊天。</p>}
        {messages.length > 0 && <ul className="deferred-list">{messages.map((m) => (
          <li key={m.id}>
            <div><strong>{m.title}</strong><small>{m.goal ? "Goal" : "普通聊天"} · {m.cwd} · {date(m.created_at)}{m.image_count > 0 && ` · ${m.image_count} 张图片`}</small>
              {m.thread_id && <small>聊天 ID <code>{m.thread_id}</code></small>}
              {m.detail && <small>{m.detail}</small>}
            </div>
            <span className="badge">{states[m.status] || m.status}</span>
            {m.status === "waiting" && <button type="button" className="button" disabled={busy} onClick={() => cancel(m.id)}>取消</button>}
          </li>
        ))}</ul>}
      </div>
    </section>
  );
}
